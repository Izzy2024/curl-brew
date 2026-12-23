/**
 * NDJSON client for the Rust engine (`curlbrew-engine`).
 *
 * One line of JSON per message, over the child's stdin/stdout. Every request
 * carries an `id`; streaming events echo it so several operations can be in
 * flight at once. `stderr` is diagnostic only.
 *
 * The client never sends shell strings or raw argv: it sends a semantic
 * `ActionSpec` for `plan`, and on `execute` it re-sends the exact commands the
 * engine planned (`expected_commands`) so the engine can verify them again
 * before running anything.
 */

import { accessSync, constants, existsSync, statSync } from "node:fs";
import path from "node:path";
import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";

import type {
  ActionSpec,
  BackendClient,
  EngineEvent,
  InstalledPackage,
  PackageDetails,
  PlanResult,
  ProviderId,
  RemotePackage,
} from "./types";

const ENGINE_NAME = "curlbrew-engine";

/** Shown when no engine binary can be found on this machine. */
export const MISSING_ENGINE_MESSAGE = `curlbrew-engine binary not found. Run: make engine`;

/** Directory of the installed CLI package (the parent of `dist/`). */
export function appDirectory(): string {
  // Compiled layout is `dist/core/engine.js`, so the package root is two up.
  return path.resolve(__dirname, "..", "..");
}

function isExecutable(file: string): boolean {
  try {
    accessSync(file, constants.X_OK);
    return true;
  } catch {
    return false;
  }
}

function fromPath(name: string): string | null {
  const raw = process.env.PATH;
  if (!raw) return null;
  for (const dir of raw.split(path.delimiter)) {
    if (!dir) continue;
    const candidate = path.join(dir, name);
    if (isExecutable(candidate)) return candidate;
  }
  return null;
}

/**
 * Finds the engine binary, in order:
 *
 * 1. `CURLBREW_ENGINE_BIN`, when set and executable
 * 2. the packaged sibling, `<appDir>/bin/curlbrew-engine`
 * 3. cargo target dirs used during development
 * 4. `PATH`
 */
export function findEngineBinary(appDir: string = appDirectory()): string | null {
  const override = process.env.CURLBREW_ENGINE_BIN;
  if (override && override.length > 0 && isExecutable(override)) return override;

  const packaged = path.join(appDir, "bin", ENGINE_NAME);
  if (isExecutable(packaged)) return packaged;

  const workspace = path.resolve(appDir, "..");
  // Pick the newest executable across official CARGO_TARGET_DIR and workspace ./target
  // (forks such as huacnlee/cargo ignore CARGO_TARGET_DIR and write binaries to ./target).
  const releaseCandidates = [
    path.join("/tmp/curlbrew-cargo-target", "release", ENGINE_NAME),
    path.join(workspace, "target", "release", ENGINE_NAME),
  ];
  const debugCandidates = [
    path.join("/tmp/curlbrew-cargo-target", "debug", ENGINE_NAME),
    path.join(workspace, "target", "debug", ENGINE_NAME),
  ];
  for (const group of [releaseCandidates, debugCandidates]) {
    let newest: { file: string; mtimeMs: number } | null = null;
    for (const candidate of group) {
      if (existsSync(candidate) && isExecutable(candidate)) {
        const mtimeMs = statSync(candidate).mtimeMs;
        if (!newest || mtimeMs > newest.mtimeMs) newest = { file: candidate, mtimeMs };
      }
    }
    if (newest) return newest.file;
  }

  return fromPath(ENGINE_NAME);
}

/** Thrown when the engine binary is missing; carries the actionable message. */
export class EngineMissingError extends Error {
  readonly code = "ENGINE_MISSING";

  constructor() {
    super(`${MISSING_ENGINE_MESSAGE} (or set CURLBREW_ENGINE_BIN)`);
    this.name = "EngineMissingError";
  }
}

interface Pending {
  onEvent: (event: EngineEvent) => void;
  /** Called once for the event that settles the request. */
  settle: (event: EngineEvent) => void;
  /** True for the event that ends the request. */
  isFinal: (event: EngineEvent) => boolean;
}

export interface EngineClientOptions {
  binaryPath?: string;
  appDir?: string;
  /** Receives the engine's stderr lines; silent unless `CURLBREW_DEBUG=1`. */
  onDiagnostic?: (line: string) => void;
}

class EngineClient implements BackendClient {
  private readonly binaryPath: string;
  private readonly onDiagnostic: (line: string) => void;
  private child: ChildProcessWithoutNullStreams | null = null;
  private pending = new Map<number, Pending>();
  private buffer = "";
  private nextId = 1;
  private closed = false;

  constructor(options: EngineClientOptions = {}) {
    const binaryPath = options.binaryPath ?? findEngineBinary(options.appDir);
    if (!binaryPath) throw new EngineMissingError();
    this.binaryPath = binaryPath;
    this.onDiagnostic =
      options.onDiagnostic ??
      ((line) => {
        if (process.env.CURLBREW_DEBUG === "1") process.stderr.write(`engine: ${line}\n`);
      });
  }

  scan(onEvent: (event: EngineEvent) => void): { cancel(): void; done: Promise<void> } {
    return this.stream(
      { op: "scan" },
      onEvent,
      (event) => event.event === "scan_done",
      () => undefined
    );
  }

  details(pkg: InstalledPackage): Promise<PackageDetails> {
    return this.request<PackageDetails>(
      {
        op: "details",
        provider: pkg.provider,
        kind: pkg.kind,
        name: pkg.name,
      },
      (event) => (event.event === "details" ? event.details : null)
    );
  }

  search(provider: ProviderId, query: string): Promise<RemotePackage[]> {
    return this.request<RemotePackage[]>(
      { op: "search", provider, query },
      (event) => (event.event === "search_results" ? event.items : null)
    );
  }

  plan(action: ActionSpec): Promise<PlanResult> {
    return this.request<PlanResult>({ op: "plan", action }, (event) =>
      event.event === "plan"
        ? { title: event.title, warning: event.warning, commands: event.commands }
        : null
    );
  }

  execute(
    action: ActionSpec,
    expectedCommands: string[],
    dryRun: boolean,
    onEvent: (event: EngineEvent) => void,
    sudoPassword?: string
  ): { cancel(): void; done: Promise<{ succeeded: boolean; cancelled: boolean; summary: string }> } {
    let result = { succeeded: false, cancelled: false, summary: "" };
    // The engine reports a refused execute (mismatched or empty plan) as a single
    // `error` event, so the summary has to be captured before `stream` settles.
    const forward = (event: EngineEvent) => {
      if (event.event === "error") {
        result = { succeeded: false, cancelled: false, summary: event.message };
      } else if (event.event === "op_finished") {
        result = {
          succeeded: event.succeeded,
          cancelled: event.cancelled,
          summary: event.summary,
        };
      }
      onEvent(event);
    };
    const hasPassword = typeof sudoPassword === "string" && sudoPassword.length > 0;
    const payload: Record<string, unknown> = hasPassword
      ? {
          op: "execute_sudo",
          action,
          expected_commands: expectedCommands,
          dry_run: dryRun,
          sudo_password: sudoPassword,
        }
      : {
          op: "execute",
          action,
          expected_commands: expectedCommands,
          dry_run: dryRun,
        };
    return this.stream(
      payload,
      forward,
      (event) => event.event === "op_finished",
      () => result
    );
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    const child = this.child;
    this.child = null;
    this.failAll(new Error("curlbrew-engine connection closed"));
    if (child) {
      try {
        child.stdin.end();
      } catch {
        /* already gone */
      }
      try {
        child.kill();
      } catch {
        /* already gone */
      }
      child.stdout.removeAllListeners();
      child.stderr.removeAllListeners();
    }
  }

  /** Runs a streaming request and resolves when it finishes. */
  private stream<T>(
    body: Record<string, unknown>,
    onEvent: (event: EngineEvent) => void,
    isFinal: (event: EngineEvent) => boolean,
    finish: () => T
  ): { cancel(): void; done: Promise<T> } {
    const id = this.nextId++;
    let settled = false;
    let resolve!: (value: T) => void;
    let reject!: (error: Error) => void;
    const done = new Promise<T>((res, rej) => {
      resolve = res;
      reject = rej;
    });
    const settle = () => {
      if (settled) return;
      settled = true;
      this.pending.delete(id);
      resolve(finish());
    };
    this.pending.set(id, {
      onEvent,
      settle: () => settle(),
      isFinal: (event) => {
        if (event.event === "error") return true;
        return isFinal(event);
      },
    });
    const sent = this.write({ id, ...body });
    if (!sent) {
      this.pending.delete(id);
      settled = true;
      reject(new Error(MISSING_ENGINE_MESSAGE));
    }
    return {
      cancel: () => {
        if (settled || this.closed) return;
        this.write({ id, op: "cancel" });
      },
      done,
    };
  }

  /** Runs a one-shot request (details / search / plan). */
  private request<T>(body: Record<string, unknown>, read: (event: EngineEvent) => T | null): Promise<T> {
    const id = this.nextId++;
    return new Promise<T>((resolve, reject) => {
      let settled = false;
      this.pending.set(id, {
        onEvent: () => undefined,
        settle: (event) => {
          if (settled) return;
          settled = true;
          this.pending.delete(id);
          if (event.event === "error") {
            reject(new Error(event.message));
            return;
          }
          const value = read(event);
          if (value === null) {
            reject(new Error(`unexpected reply to ${String(body.op)}`));
            return;
          }
          resolve(value);
        },
        isFinal: (event) => {
          if (event.event === "error") return true;
          return read(event) !== null;
        },
      });
      if (!this.write({ id, ...body })) {
        this.pending.delete(id);
        settled = true;
        reject(new EngineMissingError());
      }
    });
  }

  private ensureChild(): ChildProcessWithoutNullStreams | null {
    if (this.closed) return null;
    if (this.child) return this.child;
    let child: ChildProcessWithoutNullStreams;
    try {
      child = spawn(this.binaryPath, [], { stdio: ["pipe", "pipe", "pipe"] });
    } catch (error) {
      this.failAll(toError(error));
      return null;
    }
    this.child = child;
    child.stdout.setEncoding("utf8");
    child.stdout.on("data", (chunk: string) => this.onChunk(chunk));
    child.stderr.setEncoding("utf8");
    child.stderr.on("data", (chunk: string) => {
      for (const line of chunk.split(/\r?\n/)) {
        if (line.trim().length > 0) this.onDiagnostic(line);
      }
    });
    child.on("error", (error) => {
      this.failAll(toError(error));
    });
    child.on("exit", (code, signal) => {
      if (this.child === child) this.child = null;
      if (this.closed) return;
      const reason =
        code === 0
          ? "curlbrew-engine exited"
          : `curlbrew-engine exited (${signal ?? `code ${code ?? "?"}`})`;
      this.failAll(new Error(reason));
    });
    return child;
  }

  private write(message: Record<string, unknown>): boolean {
    const child = this.ensureChild();
    if (!child || !child.stdin.writable) return false;
    try {
      child.stdin.write(`${JSON.stringify(message)}\n`);
      return true;
    } catch (error) {
      this.failAll(toError(error));
      return false;
    }
  }

  private onChunk(chunk: string): void {
    this.buffer += chunk;
    let newline = this.buffer.indexOf("\n");
    while (newline >= 0) {
      const line = this.buffer.slice(0, newline).trim();
      this.buffer = this.buffer.slice(newline + 1);
      if (line.length > 0) this.onLine(line);
      newline = this.buffer.indexOf("\n");
    }
    // A single runaway line must not grow without bound.
    if (this.buffer.length > 8 * 1024 * 1024) this.buffer = "";
  }

  private onLine(line: string): void {
    let event: EngineEvent;
    try {
      event = JSON.parse(line) as EngineEvent;
    } catch {
      this.onDiagnostic(`malformed event: ${line.slice(0, 200)}`);
      return;
    }
    if (!event || typeof event !== "object" || typeof event.event !== "string") {
      this.onDiagnostic(`unexpected event: ${line.slice(0, 200)}`);
      return;
    }
    const pending = typeof event.id === "number" ? this.pending.get(event.id) : undefined;
    if (!pending) {
      this.onDiagnostic(`stray event: ${event.event}`);
      return;
    }
    try {
      pending.onEvent(event);
    } catch (error) {
      this.onDiagnostic(`event handler failed: ${toError(error).message}`);
    }
    if (pending.isFinal(event)) pending.settle(event);
  }

  private failAll(error: Error): void {
    const entries = [...this.pending.values()];
    this.pending.clear();
    for (const entry of entries) {
      try {
        entry.onEvent({ event: "error", message: error.message });
      } catch {
        /* handler failure must not mask the shutdown */
      }
      entry.settle({ event: "error", message: error.message });
    }
  }
}

function toError(value: unknown): Error {
  if (value instanceof Error) return value;
  return new Error(typeof value === "string" ? value : String(value));
}

/** Creates the NDJSON client. Throws {@link EngineMissingError} without a binary. */
export function createEngineClient(options: EngineClientOptions = {}): BackendClient {
  return new EngineClient(options);
}
