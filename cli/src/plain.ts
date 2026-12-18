/**
 * `--plain` and `--json`: the scriptable, no-Pixel path.
 *
 * Runs the same backend as the TUI (`--demo` or the NDJSON engine), collects one
 * scan, prints a summary and exits. Never plans, never executes, never writes
 * anything on this machine.
 */

import { readFileSync } from "node:fs";
import path from "node:path";

import { PROVIDER_IDS, SECTION, activeProviderIds } from "./core/categories";
import { createDemoClient } from "./core/demo";
import { createEngineClient } from "./core/engine";
import { formatExportJson } from "./core/export";
import { kindLabel, plural, tilde } from "./core/format";
import { emptyScanSnapshot, indexUpgrades } from "./core/types";
import type {
  EngineEvent,
  PackageUpgrade,
  ProviderId,
  ScanSnapshot,
} from "./core/types";

const PACKAGE_VERSION = (() => {
  try {
    const raw = readFileSync(path.join(__dirname, "..", "package.json"), "utf8");
    const parsed = JSON.parse(raw) as { version?: string };
    return parsed.version ?? "0.0.0";
  } catch {
    return "0.0.0";
  }
})();

/** Text and JSON output for terminals without graphics and for scripts. */
export async function runPlain(args: string[]): Promise<void> {
  const demoLinux = args.includes("--demo-linux");
  const demo = args.includes("--demo") || demoLinux;
  const json = args.includes("--json");
  const exportMode = args.includes("--export");
  const dryRun = args.includes("--dry-run");
  const live = process.stderr.isTTY === true && !json && !exportMode;
  const client = demo
    ? createDemoClient(demoLinux ? { platform: "linux" } : {})
    : createEngineClient();
  const scan: ScanSnapshot = emptyScanSnapshot();
  scan.phase = "scanning";

  const handle = client.scan((event: EngineEvent) => {
    collect(scan, event);
    if (!live) return;
    const status = statusLine(scan);
    if (!status) return;
    const columns = process.stderr.columns ?? 80;
    process.stderr.write(`\r\x1b[2K${status.slice(0, Math.max(0, columns - 1))}`);
  });

  const onSignal = () => {
    handle.cancel();
    if (live) process.stderr.write("\r\x1b[2K");
    process.exit(130);
  };
  process.once("SIGINT", onSignal);
  try {
    await handle.done;
  } finally {
    process.removeListener("SIGINT", onSignal);
    client.close();
    if (live) process.stderr.write("\r\x1b[2K");
  }

  scan.phase = "done";

  const hasData =
    Object.keys(scan.snapshots).length > 0 ||
    Object.keys(scan.packages).length > 0 ||
    scan.installers.length > 0;
  if (!hasData && scan.errors.length > 0) {
    throw new Error(scan.errors[0]);
  }

  process.stdout.write(
    exportMode
      ? formatExportJson(scan, { version: PACKAGE_VERSION, demo })
      : json
        ? toJson(scan, demo, dryRun)
        : toText(scan, demo, dryRun)
  );
}

/** Folds one engine event into the snapshot. */
function collect(scan: ScanSnapshot, event: EngineEvent): void {
  switch (event.event) {
    case "hello":
      // The engine says which managers this machine has, so a Mac never prints
      // apt/dnf/pacman/flatpak as missing and a Linux box lists what it has.
      scan.providers = PROVIDER_IDS.filter((id) => event.providers.includes(id));
      return;
    case "scan_progress":
      scan.stage = event.stage;
      scan.current = event.current;
      return;
    case "provider_snapshot":
      scan.snapshots[event.snapshot.id] = event.snapshot;
      return;
    case "packages":
      scan.packages[event.provider] = event.items;
      return;
    case "installers":
      scan.installers = event.items;
      return;
    case "upgrades":
      scan.upgrades = indexUpgrades(event.items);
      return;
    case "scan_done":
      scan.phase = "done";
      scan.cancelled = event.cancelled;
      return;
    case "error":
      scan.errors.push(event.message);
      return;
    default:
      return;
  }
}

function statusLine(scan: ScanSnapshot): string | null {
  if (scan.phase === "done") return null;
  switch (scan.stage) {
    case "providers":
      return `Reading ${scan.current ?? "package managers"}…`;
    case "installers":
      return "Checking official installers…";
    case "upgrades":
      return "Looking for updates…";
    default:
      return "Starting…";
  }
}

function packageCount(scan: ScanSnapshot): number {
  let total = 0;
  for (const provider of PROVIDER_IDS) total += scan.packages[provider]?.length ?? 0;
  return total;
}

function updatesFor(scan: ScanSnapshot, provider: ProviderId): PackageUpgrade[] {
  return Object.values(scan.upgrades).filter((upgrade) => upgrade.provider === provider);
}

function managerName(provider: ProviderId): string {
  return SECTION[provider].name;
}

function managerStatus(scan: ScanSnapshot, provider: ProviderId): string {
  const snapshot = scan.snapshots[provider];
  if (!snapshot) return "not scanned";
  switch (snapshot.status) {
    case "available":
      return snapshot.version ? snapshot.version : "available";
    case "missing":
      return "not installed";
    case "failed":
      return snapshot.error ? `failed: ${snapshot.error}` : "failed";
  }
}

function toJson(scan: ScanSnapshot, demo: boolean, dryRun: boolean): string {
  const active = activeProviderIds(scan);
  const managers = active.map((provider) => {
    const snapshot = scan.snapshots[provider] ?? null;
    return {
      id: provider,
      name: managerName(provider),
      status: snapshot?.status ?? "missing",
      version: snapshot?.version ?? null,
      binary: snapshot?.binary ?? null,
      package_count: scan.packages[provider]?.length ?? 0,
      updates: updatesFor(scan, provider).length,
      error: snapshot?.error ?? snapshot?.load_error ?? null,
    };
  });

  const packages: Record<string, unknown[]> = {};
  for (const provider of active) {
    packages[provider] = scan.packages[provider] ?? [];
  }

  return (
    JSON.stringify(
      {
        version: PACKAGE_VERSION,
        demo,
        dry_run: dryRun,
        cancelled: scan.cancelled,
        totals: {
          managers: managers.filter((manager) => manager.status === "available").length,
          packages: packageCount(scan),
          updates: Object.keys(scan.upgrades).length,
          curl_tools: scan.installers.filter((entry) => entry.installed).length,
        },
        managers,
        packages,
        updates: Object.values(scan.upgrades),
        installers: scan.installers,
        errors: scan.errors,
      },
      null,
      2
    ) + "\n"
  );
}

function toText(scan: ScanSnapshot, demo: boolean, dryRun: boolean): string {
  const lines: string[] = [];
  const installed = packageCount(scan);
  const updates = Object.values(scan.upgrades);
  const managers = activeProviderIds(scan).filter((provider) => scan.snapshots[provider]);
  const tools = scan.installers.filter((entry) => entry.installed);

  lines.push(
    `Curlbrew ${PACKAGE_VERSION} · ${plural(managers.length, "manager")} · ${plural(
      installed,
      "package"
    )} · ${plural(updates.length, "update")}`
  );
  if (demo) lines.push("demo data: nothing on this machine was read or changed");
  if (dryRun) lines.push("dry run: nothing will be executed");

  lines.push("", "Managers");
  if (managers.length === 0) {
    lines.push("  none found");
  } else {
    const nameWidth = Math.max(...managers.map((provider) => managerName(provider).length));
    for (const provider of managers) {
      const snapshot = scan.snapshots[provider];
      const pending = updatesFor(scan, provider).length;
      const count = scan.packages[provider]?.length ?? 0;
      const binary = snapshot?.binary ? tilde(snapshot.binary) : snapshot?.expected_binary ?? "";
      const parts = [
        managerName(provider).padEnd(nameWidth),
        managerStatus(scan, provider).padEnd(22),
        plural(count, "package").padEnd(12),
        pending === 0 ? "up to date" : plural(pending, "update"),
        binary,
      ];
      lines.push(`  ${parts.filter((part) => part.length > 0).join("  ").trimEnd()}`);
    }
  }

  if (updates.length > 0) {
    lines.push("", `Updates (${updates.length})`);
    const rows = [...updates].sort(
      (left, right) =>
        PROVIDER_IDS.indexOf(left.provider) - PROVIDER_IDS.indexOf(right.provider) ||
        left.name.toLowerCase().localeCompare(right.name.toLowerCase())
    );
    const nameWidth = Math.max(...rows.map((row) => row.name.length));
    const versionWidth = Math.max(
      ...rows.map((row) => `${row.installed_version} → ${row.available_version}`.length)
    );
    for (const row of rows) {
      const versions = `${row.installed_version} → ${row.available_version}`;
      const tags = [managerName(row.provider), kindLabel(row.kind)];
      if (row.pinned) tags.push("pinned");
      lines.push(
        `  ${row.name.padEnd(nameWidth)}  ${versions.padEnd(versionWidth)}  ${tags.join(" · ")}`
      );
    }
    const pinned = updates.filter((row) => row.pinned).length;
    if (pinned > 0) {
      lines.push("", `  ${plural(pinned, "package")} pinned: you decide when to move ${pinned === 1 ? "it" : "them"}.`);
    }
  } else {
    lines.push("", "Everything is up to date.");
  }

  if (scan.installers.length > 0) {
    lines.push("", `Official curl tools (${tools.length} installed)`);
    const nameWidth = Math.max(...scan.installers.map((entry) => entry.name.length));
    const paths = scan.installers.map((entry) => (entry.installed ? tilde(entry.path ?? "") : ""));
    const pathWidth = Math.max(0, ...paths.map((where) => where.length));
    scan.installers.forEach((entry, index) => {
      const status = entry.installed ? "installed" : "missing";
      const version = entry.version ?? "";
      const versionSuffix = version.length > 0 ? `  ${version}` : "";
      lines.push(
        `  ${entry.name.padEnd(nameWidth)}  ${status.padEnd(10)}  ${paths[index].padEnd(
          pathWidth
        )}${versionSuffix}`.trimEnd()
      );
    });
  }

  if (scan.errors.length > 0) {
    lines.push("", "Problems");
    for (const message of scan.errors) lines.push(`  ${message}`);
  }

  if (scan.cancelled) lines.push("", "Scan cancelled.");

  return lines.join("\n") + "\n";
}
