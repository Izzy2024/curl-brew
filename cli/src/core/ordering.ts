/**
 * Client-side filter and ordering for the installed list.
 *
 * Mirrors `crates/curlbrew-core/src/ordering.rs` (`PackageOrdering::arrange`):
 * case-insensitive match on name and summary, optional updates-only and kind
 * filters, then `updatesFirst` / `name` / `version` ordering. `updatesFirst` and
 * `version` stay stable by falling back to the case-insensitive name.
 */

import { compareVersions } from "./format";
import type { InstalledPackage, KindFilter, PackageKind, PackageUpgrade, SortMode } from "./types";

export interface ArrangeOptions {
  query: string;
  updatesOnly: boolean;
  kindFilter: KindFilter;
  sort: SortMode;
}

/** Kind filters in the order the interface cycles them. */
export const KIND_CYCLE: KindFilter[] = [
  "all",
  "formula",
  "cask",
  "globalPackage",
  "tool",
  "systemPackage",
  "flatpak",
];

/** Applies query, updates-only filter, kind filter and the requested sort. */
export function arrangePackages(
  packages: readonly InstalledPackage[],
  upgradesById: Readonly<Record<string, PackageUpgrade>>,
  opts: ArrangeOptions
): InstalledPackage[] {
  const query = opts.query.trim().toLowerCase();
  const filtered = packages.filter((pkg) => {
    if (query.length > 0 && !matches(pkg, query)) return false;
    if (opts.updatesOnly && !hasUpgrade(pkg, upgradesById)) return false;
    if (opts.kindFilter !== "all" && pkg.kind !== opts.kindFilter) return false;
    return true;
  });
  return sortPackages(filtered, upgradesById, opts.sort);
}

/** The search matches the name and the summary, case-insensitively. */
function matches(pkg: InstalledPackage, lowerQuery: string): boolean {
  if (pkg.name.toLowerCase().includes(lowerQuery)) return true;
  return pkg.summary.length > 0 && pkg.summary.toLowerCase().includes(lowerQuery);
}

/**
 * Finds the pending upgrade matching an installed package.
 * Homebrew lists formulas by short name (`opencode-v2`) while `brew outdated`
 * reports tap-qualified names (`anomalyco/tap/opencode-v2`), so we match both.
 */
export function findUpgradeFor(
  pkg: Pick<InstalledPackage, "id" | "name" | "provider" | "kind">,
  upgradesById: Readonly<Record<string, PackageUpgrade>>
): PackageUpgrade | undefined {
  if (Object.prototype.hasOwnProperty.call(upgradesById, pkg.id)) {
    return upgradesById[pkg.id];
  }
  if (pkg.provider === "homebrew") {
    const suffix = `/${pkg.name}`;
    for (const upgrade of Object.values(upgradesById)) {
      if (upgrade.provider === pkg.provider && upgrade.kind === pkg.kind && upgrade.name.endsWith(suffix)) {
        return upgrade;
      }
    }
  }
  return undefined;
}

function hasUpgrade(
  pkg: InstalledPackage,
  upgradesById: Readonly<Record<string, PackageUpgrade>>
): boolean {
  return findUpgradeFor(pkg, upgradesById) !== undefined;
}

/** Sorts a copy of the list with the requested strategy. */
function sortPackages(
  packages: InstalledPackage[],
  upgradesById: Readonly<Record<string, PackageUpgrade>>,
  sort: SortMode
): InstalledPackage[] {
  const sorted = packages.slice();
  switch (sort) {
    case "updatesFirst":
      sorted.sort((left, right) => {
        const leftHas = hasUpgrade(left, upgradesById);
        const rightHas = hasUpgrade(right, upgradesById);
        if (leftHas !== rightHas) return leftHas ? -1 : 1;
        return byName(left, right);
      });
      return sorted;
    case "name":
      sorted.sort(byName);
      return sorted;
    case "version":
      sorted.sort((left, right) => {
        const order = compareVersions(left.version, right.version);
        // Newest version first.
        if (order !== 0) return -order;
        return byName(left, right);
      });
      return sorted;
  }
}

function byName(left: InstalledPackage, right: InstalledPackage): number {
  const a = left.name.toLowerCase();
  const b = right.name.toLowerCase();
  if (a !== b) return a < b ? -1 : 1;
  if (left.name === right.name) return 0;
  return left.name < right.name ? -1 : 1;
}

/** Kinds present in the list, in the order the filters are shown. */
export function availableKinds(packages: readonly InstalledPackage[]): PackageKind[] {
  const order: PackageKind[] = [
    "formula",
    "cask",
    "globalPackage",
    "tool",
    "systemPackage",
    "flatpak",
  ];
  return order.filter((kind) => packages.some((pkg) => pkg.kind === kind));
}

/** Next kind filter in the cycle, skipping kinds the list does not contain. */
export function nextKindFilter(current: KindFilter, kinds: readonly PackageKind[]): KindFilter {
  const usable = KIND_CYCLE.filter((kind) => kind === "all" || kinds.includes(kind));
  const index = usable.indexOf(current);
  if (index < 0) return usable[0] ?? "all";
  return usable[(index + 1) % usable.length];
}

/** Next sort mode in the cycle. */
export function nextSort(current: SortMode): SortMode {
  switch (current) {
    case "updatesFirst":
      return "name";
    case "name":
      return "version";
    case "version":
      return "updatesFirst";
  }
}
