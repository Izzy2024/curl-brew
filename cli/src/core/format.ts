/** Small text helpers shared by the TUI and the plain/JSON output. */

import { homedir } from "node:os";
import type { PackageKind } from "./types";

/** Replaces the home directory with `~` so paths stay short. */
export function tilde(path: string, home: string = homedir()): string {
  if (!path) return path;
  if (path === home) return "~";
  if (path.startsWith(home + "/")) return "~" + path.slice(home.length);
  return path;
}

/** Cuts text to `max` characters, ending with an ellipsis when it had to cut. */
export function truncate(text: string, max: number): string {
  const flat = text.replace(/\s+/g, " ").trim();
  if (max <= 0) return "";
  if (flat.length <= max) return flat;
  if (max === 1) return "…";
  return flat.slice(0, max - 1).trimEnd() + "…";
}

/** Short label for a package kind, as shown in lists. */
export function kindLabel(kind: PackageKind): string {
  switch (kind) {
    case "formula":
      return "formula";
    case "cask":
      return "cask";
    case "globalPackage":
      return "global";
    case "tool":
      return "tool";
    case "systemPackage":
      return "sistema";
    case "flatpak":
      return "flatpak";
  }
}

/** Drops control characters and collapses whitespace, for one-line rendering. */
export function cleanName(text: string): string {
  let out = "";
  for (const char of text) {
    const code = char.codePointAt(0) ?? 0;
    if (code < 0x20 || code === 0x7f) {
      out += " ";
      continue;
    }
    out += char;
  }
  return out.replace(/\s+/g, " ").trim();
}

/** `1 package` / `2 packages`, with an optional irregular plural. */
export function plural(n: number, one: string, many?: string): string {
  return `${n} ${n === 1 ? one : (many ?? `${one}s`)}`;
}

/**
 * Compares versions chunk by chunk, like `curlbrew-core`'s `VersionText`.
 *
 * `1.10.0` is greater than `1.9.2`; chunks that are not numbers compare as
 * text. When one version is a prefix of the other, the longer one wins.
 * Returns a negative number, zero, or a positive number.
 */
export function compareVersions(a: string, b: string): number {
  const left = splitVersion(a);
  const right = splitVersion(b);
  const shared = Math.min(left.length, right.length);
  for (let index = 0; index < shared; index += 1) {
    const one = left[index];
    const other = right[index];
    const oneNumber = numericChunk(one);
    const otherNumber = numericChunk(other);
    if (oneNumber !== null && otherNumber !== null) {
      if (oneNumber !== otherNumber) return oneNumber < otherNumber ? -1 : 1;
      continue;
    }
    const lowerOne = one.toLowerCase();
    const lowerOther = other.toLowerCase();
    if (lowerOne !== lowerOther) return lowerOne < lowerOther ? -1 : 1;
  }
  if (left.length === right.length) return 0;
  return left.length < right.length ? -1 : 1;
}

function splitVersion(text: string): string[] {
  const parts: string[] = [];
  for (const part of text.split(/[._-]/)) {
    if (part.length > 0) parts.push(part);
  }
  if (parts.length === 0) parts.push("0");
  return parts;
}

function numericChunk(text: string): number | null {
  if (!/^\d+$/.test(text)) return null;
  // Leading zeros still compare numerically; `Number` keeps it exact enough for
  // real package versions while `BigInt` would break `1e999` style junk.
  const value = Number(text);
  return Number.isFinite(value) ? value : null;
}
