/**
 * Sidebar sections: order, names, colors and blurbs.
 *
 * Order is the order of the meter segments, of the sidebar and of the legend.
 * Colors match the `fix-storage` palette saturation.
 */

import type { ProviderId, SectionId } from "./types";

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

/** Package managers, in the order the engine inventories them. */
export const PROVIDER_IDS: ProviderId[] = ["homebrew", "npm", "pnpm", "bun", "cargo"];

/** True when the section is a single package manager. */
export function isProviderSection(id: SectionId): id is ProviderId {
  return (PROVIDER_IDS as string[]).includes(id);
}
