/** Deterministic, shell-free inventory export for reinstalling packages later. */

import { PROVIDER_IDS } from "./categories";
import type {
  InstalledPackage,
  PackageKind,
  ProviderId,
  ProviderSnapshot,
  ScanSnapshot,
} from "./types";

export interface ExportOptions {
  version: string;
  demo: boolean;
  /** Injectable timestamp for deterministic callers and tests. */
  exportedAt?: string;
}

export interface ExportInstaller {
  id: string;
  name: string;
  version: string | null;
  path: string | null;
  officialCommand: string;
}

export interface ExportManifest {
  schemaVersion: 1;
  version: string;
  exportedAt: string;
  demo: boolean;
  managers: ProviderSnapshot[];
  packages: InstalledPackage[];
  installers: ExportInstaller[];
  reinstallCommands: string[];
}

const KIND_ORDER: readonly PackageKind[] = [
  "formula",
  "cask",
  "globalPackage",
  "tool",
  "systemPackage",
  "flatpak",
];

function compareText(left: string, right: string): number {
  return left < right ? -1 : left > right ? 1 : 0;
}

function providerRank(provider: string): number {
  const known = PROVIDER_IDS.indexOf(provider as ProviderId);
  if (known >= 0) return known;
  return provider === "cargo" ? PROVIDER_IDS.length : PROVIDER_IDS.length + 1;
}

function kindRank(kind: PackageKind): number {
  const known = KIND_ORDER.indexOf(kind);
  return known >= 0 ? known : KIND_ORDER.length;
}

function comparePackages(left: InstalledPackage, right: InstalledPackage): number {
  return (
    providerRank(left.provider) - providerRank(right.provider) ||
    compareText(left.provider, right.provider) ||
    kindRank(left.kind) - kindRank(right.kind) ||
    compareText(left.kind, right.kind) ||
    compareText(left.name.toLowerCase(), right.name.toLowerCase()) ||
    compareText(left.name, right.name) ||
    compareText(left.id, right.id)
  );
}

function safePackageName(name: string): boolean {
  const chars = [...name];
  if (chars.length < 1 || chars.length > 200) return false;
  if (chars[0] === "-" || chars[0] === "." || chars[0] === "/") return false;
  if (name.includes("..") || name.includes("//")) return false;
  return chars.every((char) => /[A-Za-z0-9@._+\/-]/.test(char));
}

function reinstallCommand(pkg: InstalledPackage): string | null {
  if (!safePackageName(pkg.name) || pkg.summary.startsWith("Origen: ")) return null;
  const provider: string = pkg.provider;
  switch (provider) {
    case "homebrew":
      if (pkg.kind === "formula") return `brew install --formula -- ${pkg.name}`;
      if (pkg.kind === "cask") return `brew install --cask -- ${pkg.name}`;
      return null;
    case "apt":
      return `sudo apt install -y -- ${pkg.name}`;
    case "dnf":
      return `sudo dnf install -y -- ${pkg.name}`;
    case "pacman":
      return `sudo pacman -S --noconfirm -- ${pkg.name}`;
    case "flatpak":
      return `flatpak install --user -y flathub ${pkg.name}`;
    case "npm":
      return `npm install --global -- ${pkg.name}`;
    case "pnpm":
      return `pnpm add --global -- ${pkg.name}`;
    case "bun":
      return `bun add --global -- ${pkg.name}`;
    case "cargo":
      return `cargo install --locked -- ${pkg.name}`;
    default:
      return null;
  }
}

/** Builds a manifest without executing commands or reading anything beyond the scan. */
export function buildExportManifest(scan: ScanSnapshot, options: ExportOptions): ExportManifest {
  const managers = Object.values(scan.snapshots)
    .filter((snapshot): snapshot is ProviderSnapshot => snapshot !== undefined)
    .slice()
    .sort((left, right) =>
      providerRank(left.id) - providerRank(right.id) || compareText(left.id, right.id)
    );

  const packages: InstalledPackage[] = [];
  for (const items of Object.values(scan.packages)) {
    if (items) packages.push(...items);
  }
  packages.sort(comparePackages);

  const installers = scan.installers
    .filter((installer) => installer.installed)
    .map((installer) => ({
      id: installer.id,
      name: installer.name,
      version: installer.version,
      path: installer.path,
      officialCommand: installer.command,
    }))
    .sort((left, right) => compareText(left.id, right.id));

  const reinstallCommands = packages
    .map(reinstallCommand)
    .filter((command): command is string => command !== null);

  return {
    schemaVersion: 1,
    version: options.version,
    exportedAt: options.exportedAt ?? new Date().toISOString(),
    demo: options.demo,
    managers,
    packages,
    installers,
    reinstallCommands,
  };
}

export function formatExportJson(scan: ScanSnapshot, options: ExportOptions): string {
  return JSON.stringify(buildExportManifest(scan, options), null, 2) + "\n";
}
