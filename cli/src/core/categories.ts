/**
 * Sidebar sections: order, names, colors and blurbs.
 *
 * Order is the order of the meter segments, of the sidebar and of the legend.
 * Colors match the `fix-storage` palette saturation.
 *
 * The sidebar is not fixed: macOS only has Homebrew and the language managers,
 * while Linux distributions add `apt`, `dnf`, `pacman` and `flatpak`. The
 * helpers at the bottom of this module turn "what this machine has" into the
 * exact section list the interface draws, so a Mac never shows Arch's manager
 * and a Linux box never shows a manager it does not have.
 */

import type { ProviderId, ScanSnapshot, SectionId } from "./types";

/** One selectable section of the interface. */
export interface Section {
  id: SectionId;
  name: string;
  color: [number, number, number];
  blurb: string;
}

/** Sections in display order. */
export const SECTIONS: Section[] = [
  {
    id: "overview",
    name: "Updates",
    color: [251, 191, 36],
    blurb: "Pending updates across all package managers.",
  },
  {
    id: "apt",
    name: "apt",
    color: [235, 87, 87],
    blurb: "Paquetes del sistema Debian y Ubuntu gestionados con apt.",
  },
  {
    id: "dnf",
    name: "dnf",
    color: [59, 130, 246],
    blurb: "Paquetes del sistema Fedora, RHEL y derivados con dnf.",
  },
  {
    id: "pacman",
    name: "pacman",
    color: [23, 147, 209],
    blurb: "Paquetes del sistema Arch Linux gestionados con pacman.",
  },
  {
    id: "flatpak",
    name: "Flatpak",
    color: [139, 92, 246],
    blurb: "Aplicaciones Flatpak del remoto flathub.",
  },
  {
    id: "homebrew",
    name: "Homebrew",
    color: [249, 115, 22],
    blurb: "Formulae and casks managed via brew.",
  },
  {
    id: "npm",
    name: "npm",
    color: [239, 68, 68],
    blurb: "Global Node.js packages managed via npm.",
  },
  {
    id: "pnpm",
    name: "pnpm",
    color: [234, 179, 8],
    blurb: "Global packages managed via pnpm.",
  },
  {
    id: "bun",
    name: "bun",
    color: [236, 72, 153],
    blurb: "Global packages in ~/.bun/install/global.",
  },
  {
    id: "cargo",
    name: "cargo",
    color: [245, 158, 11],
    blurb: "Rust binary tools installed via cargo install.",
  },
  {
    id: "installers",
    name: "Installers",
    color: [34, 211, 238],
    blurb: "Official allowlisted curl | sh tool installers.",
  },
];

/** `SECTIONS` keyed by id. */
export const SECTION: Record<SectionId, Section> = Object.fromEntries(
  SECTIONS.map((section) => [section.id, section])
) as Record<SectionId, Section>;

/**
 * Every package manager, in canonical display order: the Linux system managers
 * first, then the ones that exist on both platforms.
 *
 * `activeProviderIds` always answers in this order, so a machine's sidebar never
 * depends on the order the engine happened to report.
 */
export const PROVIDER_IDS: ProviderId[] = [
  "apt",
  "dnf",
  "pacman",
  "flatpak",
  "homebrew",
  "npm",
  "pnpm",
  "bun",
  "cargo",
];

/** Managers a macOS machine can reasonably have. */
const DARWIN_PROVIDER_IDS: ProviderId[] = ["homebrew", "npm", "pnpm", "bun", "cargo"];

/** Managers a Linux machine can reasonably have. */
const LINUX_PROVIDER_IDS: ProviderId[] = [
  "apt",
  "dnf",
  "pacman",
  "flatpak",
  "homebrew",
  "npm",
  "pnpm",
  "bun",
  "cargo",
];

/** True when the section is a single package manager. */
export function isProviderSection(id: SectionId): id is ProviderId {
  return (PROVIDER_IDS as string[]).includes(id);
}

/** True when the value names a package manager. */
export function isProviderId(value: string): value is ProviderId {
  return (PROVIDER_IDS as string[]).includes(value);
}

/**
 * Managers to assume before the scan says anything, decided by the platform
 * (`process.platform` by default): five on macOS, all nine on Linux.
 */
export function defaultProviderIds(platform: string = process.platform): ProviderId[] {
  return platform === "darwin" ? [...DARWIN_PROVIDER_IDS] : [...LINUX_PROVIDER_IDS];
}

/** Sorts whatever a caller reported into canonical order, dropping unknown ids. */
function inCanonicalOrder(ids: readonly string[]): ProviderId[] {
  const present = new Set(ids.filter(isProviderId));
  return PROVIDER_IDS.filter((id) => present.has(id));
}

/**
 * Managers this machine has, in canonical order.
 *
 * 1. `scan.providers` (the engine's `hello`) wins: it is the exact answer.
 * 2. Otherwise the managers already present in `scan.snapshots` describe what is
 *    actually installed, so a Mac never lists `apt` as "missing".
 * 3. While the scan has not produced anything yet, fall back to the platform.
 */
export function activeProviderIds(scan: ScanSnapshot, platform: string = process.platform): ProviderId[] {
  const reported = scan.providers ?? [];
  if (reported.length > 0) {
    const ordered = inCanonicalOrder(reported);
    if (ordered.length > 0) return ordered;
  }
  const snapshotted = Object.keys(scan.snapshots ?? {});
  const ordered = inCanonicalOrder(snapshotted);
  if (ordered.length > 0) return ordered;
  return defaultProviderIds(platform);
}

/**
 * The sidebar, in draw order: updates first, then only the managers this machine
 * has, then the curl installers.
 */
export function visibleSections(scan: ScanSnapshot, platform: string = process.platform): Section[] {
  const managers = activeProviderIds(scan, platform)
    .map((id) => SECTION[id])
    .filter((section): section is Section => section !== undefined);
  return [SECTION.overview, ...managers, SECTION.installers];
}
