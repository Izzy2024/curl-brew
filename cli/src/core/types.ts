/**
 * Shared domain and NDJSON protocol types.
 *
 * These types are the contract between the Pixel/React UI (`src/ui/**`), the
 * plain/JSON renderer (`src/plain.ts`) and the Rust engine
 * (`crates/curlbrew-engine`, NDJSON over stdin/stdout).
 *
 * The Rust side owns every security decision (allowlisted commands, argv-only
 * execution, package-name validation). The client only ever describes *what* it
 * wants in semantic terms (`ActionSpec`) and re-sends the exact commands the
 * engine planned (`expected_commands`) so the engine can verify them again.
 */

/** Sidebar sections, in display order. */
export type SectionId =
  | "overview"
  | "apt"
  | "dnf"
  | "pacman"
  | "flatpak"
  | "homebrew"
  | "npm"
  | "pnpm"
  | "bun"
  | "cargo"
  | "installers";

/**
 * Package managers the engine can inventory.
 *
 * `homebrew`, `npm`, `pnpm`, `bun` and `cargo` exist on macOS and Linux; `apt`,
 * `dnf`, `pacman` and `flatpak` only on Linux distributions. Which ones a machine
 * actually has arrives in the engine's `hello` event (`ScanSnapshot.providers`).
 */
export type ProviderId =
  | "apt"
  | "dnf"
  | "pacman"
  | "flatpak"
  | "homebrew"
  | "npm"
  | "pnpm"
  | "bun"
  | "cargo";

/** Package kinds, matching `curlbrew-core`'s serde `rename_all = "camelCase"`. */
export type PackageKind =
  | "formula"
  | "cask"
  | "globalPackage"
  | "tool"
  | "systemPackage"
  | "flatpak";

/** Ordering of the installed list, matching `curlbrew-core`'s `PackageSort`. */
export type SortMode = "updatesFirst" | "name" | "version";

/** Kind filter for the installed list, matching `PackageKindFilter`. */
export type KindFilter = "all" | PackageKind;

/** How a provider was found on this machine. */
export type ProviderStatus = "available" | "missing" | "failed";

/** One provider's inventory header. */
export interface ProviderSnapshot {
  id: ProviderId;
  name: string;
  status: ProviderStatus;
  version: string | null;
  binary: string | null;
  expected_binary: string | null;
  error: string | null;
  package_count: number;
  load_error: string | null;
}

/** A package that is installed on this machine. */
export interface InstalledPackage {
  id: string;
  name: string;
  version: string;
  provider: ProviderId;
  kind: PackageKind;
  summary: string;
  location: string | null;
}

/** A package found by a remote search. */
export interface RemotePackage {
  id: string;
  name: string;
  version: string;
  summary: string;
  provider: ProviderId;
  kind: PackageKind;
}

/** A package with an available newer version. */
export interface PackageUpgrade {
  id: string;
  name: string;
  provider: ProviderId;
  kind: PackageKind;
  installed_version: string;
  available_version: string;
  pinned: boolean;
}

/** Lazily loaded package details. */
export interface PackageDetails {
  summary: string;
  homepage: string | null;
  location: string | null;
  dependencies: string[];
  pinned: boolean;
}

/** An allowlisted official `curl | sh` tool. */
export interface CurlInstallerStatus {
  id: string;
  name: string;
  summary: string;
  command: string;
  docs_url: string;
  uninstall_command: string | null;
  installed: boolean;
  path: string | null;
  version: string | null;
}

/** One exact, verbatim command the engine plans to run. */
export interface PlannedCommandDto {
  display: string;
  summary: string;
  argv: string[];
}

/** The engine's plan for an action, shown to the user before anything runs. */
export interface PlanResult {
  title: string;
  warning: string | null;
  commands: PlannedCommandDto[];
}

/** A parsed progress frame (Homebrew queues, curl bars/meters, pnpm, npm). */
export interface DownloadProgress {
  label: string;
  fraction: number | null;
  transferred_text: string | null;
  remaining_text: string | null;
  percent_text: string | null;
  cli_bar_line: string;
  is_finished: boolean;
}

/** One explicitly selected package in a batch upgrade. */
export interface SelectedPackageSpec {
  provider: ProviderId | string;
  pkg_kind: PackageKind;
  name: string;
}

/**
 * What the user asked for, semantically. Never a shell string and never raw
 * argv: the engine re-plans it through the provider/catalog and verifies the result.
 */
export type ActionSpec =
  | { kind: "upgrade"; provider: ProviderId; pkg_kind: PackageKind; name: string }
  | { kind: "uninstall"; provider: ProviderId; pkg_kind: PackageKind; name: string }
  | { kind: "install"; provider: ProviderId; pkg_kind: PackageKind; name: string }
  | { kind: "upgrade_all"; provider: ProviderId | null }
  | { kind: "upgrade_selected"; items: SelectedPackageSpec[] }
  | { kind: "curl_install"; installer_id: string }
  | { kind: "curl_uninstall"; installer_id: string };

/** Everything a scan collected, incrementally. */
export interface ScanSnapshot {
  phase: "idle" | "scanning" | "done";
  /**
   * Managers this machine actually has, as announced by the engine's `hello`
   * event (or deduced from the snapshots already received). Absent while the
   * scan has not said anything yet.
   */
  providers?: ProviderId[];
  stage: "providers" | "installers" | "upgrades" | null;
  current: string | null;
  snapshots: Partial<Record<ProviderId, ProviderSnapshot>>;
  packages: Partial<Record<ProviderId, InstalledPackage[]>>;
  /** Pending upgrades keyed by package id, so rendering never scans the list. */
  upgrades: Record<string, PackageUpgrade>;
  installers: CurlInstallerStatus[];
  errors: string[];
  cancelled: boolean;
}

/** One line in the live operation log. */
export interface LogEntry {
  text: string;
  is_error: boolean;
  id?: number;
  kind?: "stdout" | "stderr" | "error" | "progress" | "note";
}

/** Every event the engine can write on stdout. `event` is the tag. */
export type EngineEvent =
  | { id?: number; event: "hello"; version: string; providers: string[] }
  | {
      id?: number;
      event: "scan_progress";
      stage: "providers" | "installers" | "upgrades";
      current: string | null;
    }
  | { id?: number; event: "provider_snapshot"; snapshot: ProviderSnapshot }
  | { id?: number; event: "packages"; provider: ProviderId; items: InstalledPackage[] }
  | { id?: number; event: "installers"; items: CurlInstallerStatus[] }
  | { id?: number; event: "upgrades"; items: PackageUpgrade[] }
  | { id?: number; event: "scan_done"; cancelled: boolean }
  | { id?: number; event: "details"; package_id: string; details: PackageDetails }
  | {
      id?: number;
      event: "search_results";
      provider: ProviderId;
      query: string;
      items: RemotePackage[];
    }
  | {
      id?: number;
      event: "plan";
      title: string;
      warning: string | null;
      commands: PlannedCommandDto[];
    }
  | {
      id?: number;
      event: "op_started";
      index: number;
      total: number;
      display: string;
      summary: string;
    }
  | { id?: number; event: "op_stdout"; text: string }
  | { id?: number; event: "op_stderr"; text: string; is_error: boolean }
  | { id?: number; event: "op_progress"; progress: DownloadProgress }
  | {
      id?: number;
      event: "op_step_done";
      index: number;
      exit_code: number | null;
      succeeded: boolean;
      failure: string | null;
    }
  | {
      id?: number;
      event: "op_finished";
      succeeded: boolean;
      cancelled: boolean;
      summary: string;
    }
  | { id?: number; event: "error"; message: string };

/** Handle for a streaming operation (scan / execute). */
export interface OperationHandle<T> {
  cancel(): void;
  done: Promise<T>;
}

/** What the UI needs from a backend; the engine client and the demo implement it. */
export interface BackendClient {
  scan(onEvent: (event: EngineEvent) => void): { cancel(): void; done: Promise<void> };
  details(pkg: InstalledPackage): Promise<PackageDetails>;
  search(provider: ProviderId, query: string): Promise<RemotePackage[]>;
  plan(action: ActionSpec): Promise<PlanResult>;
  execute(
    action: ActionSpec,
    expectedCommands: string[],
    dryRun: boolean,
    onEvent: (event: EngineEvent) => void,
    sudoPassword?: string
  ): { cancel(): void; done: Promise<{ succeeded: boolean; cancelled: boolean; summary: string }> };
  close(): void;
}

/** A fresh, empty scan. */
export function emptyScanSnapshot(): ScanSnapshot {
  return {
    phase: "idle",
    stage: null,
    current: null,
    snapshots: {},
    packages: {},
    upgrades: {},
    installers: [],
    errors: [],
    cancelled: false,
  };
}

/** Turns the engine's `upgrades` list into the id-keyed map the UI stores. */
export function indexUpgrades(items: readonly PackageUpgrade[]): Record<string, PackageUpgrade> {
  const indexed: Record<string, PackageUpgrade> = {};
  for (const item of items) indexed[item.id] = item;
  return indexed;
}

/** Engine error emitted when a `sudo` plan needs a password before any step starts. */
export const SUDO_AUTH_REQUIRED_ERROR =
  "Se requiere contraseña de administrador (sudo). Ejecuta «sudo -v» en tu terminal o introduce tu contraseña en Curlbrew.";

/** Engine error emitted when `sudo -S -v` rejects the entered password. */
export const SUDO_AUTH_FAILED_ERROR = "Contraseña de administrador incorrecta (sudo).";

/** True when any planned command uses `sudo -n` elevation. */
export function planNeedsSudo(plan: PlanResult): boolean {
  return plan.commands.some(
    (cmd) =>
      cmd.argv.length >= 3 &&
      (cmd.argv[0] === "sudo" || cmd.argv[0].endsWith("/sudo")) &&
      cmd.argv[1] === "-n"
  );
}

/** True when an engine/sudo error means a password must be prompted. */
export function isSudoAuthRequiredError(text: string): boolean {
  const lower = text.toLowerCase();
  return (
    lower.includes("se requiere contraseña de administrador (sudo)") ||
    lower.includes("sudo: a password is required") ||
    lower.includes("a terminal is required to read the password") ||
    lower.includes("sudo: se requiere una contraseña")
  );
}

/** True when `sudo` rejected the password the user entered. */
export function isSudoAuthFailedError(text: string): boolean {
  const lower = text.toLowerCase();
  return (
    lower.includes("contraseña de administrador incorrecta (sudo)") ||
    lower.includes("incorrect password attempt") ||
    lower.includes("sorry, try again") ||
    lower.includes("intento de contraseña incorrecto")
  );
}
