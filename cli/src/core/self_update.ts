import { compareVersions } from "./format";

export const REPOSITORY = "Izzy2024/curl-brew";
export const RELEASES_API_URL = `https://api.github.com/repos/${REPOSITORY}/releases/latest`;
const MAX_PAYLOAD_BYTES = 1_000_000;

export interface CliReleaseInfo {
    version: string;
    tag: string;
    notesUrl: string;
}

export type CliUpdateCheckResult =
    | { status: "up_to_date"; currentVersion: string; latestVersion: string | null }
    | { status: "available"; currentVersion: string; release: CliReleaseInfo }
    | { status: "error"; currentVersion: string; message: string };

const STRICT_SEMVER = /^[0-9]+\.[0-9]+\.[0-9]+$/;

/**
 * Pure parser mirroring `crates/curlbrew-core/src/update_feed.rs`:
 * accepts only non-draft, non-prerelease releases with strict `vX.Y.Z` tags
 * and compares versions numerically (`1.10.0 > 1.9.2`).
 */
export function parseLatestCliRelease(rawJson: string, currentVersion: string): CliUpdateCheckResult {
    if (Buffer.byteLength(rawJson, "utf8") > MAX_PAYLOAD_BYTES) {
        return { status: "error", currentVersion, message: "Respuesta de GitHub demasiado grande." };
    }
    let parsed: unknown;
    try {
        parsed = JSON.parse(rawJson);
    } catch {
        return { status: "error", currentVersion, message: "La respuesta de GitHub no es JSON válido." };
    }
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
        return { status: "error", currentVersion, message: "La respuesta de GitHub no es una release válida." };
    }
    const obj = parsed as Record<string, unknown>;
    if (obj.draft === true || obj.prerelease === true) {
        return { status: "up_to_date", currentVersion, latestVersion: null };
    }
    const tag = typeof obj.tag_name === "string" ? obj.tag_name : "";
    if (!tag.startsWith("v")) {
        return { status: "error", currentVersion, message: "La release publicada no tiene una etiqueta vX.Y.Z válida." };
    }
    const version = tag.slice(1);
    if (!STRICT_SEMVER.test(version)) {
        return { status: "error", currentVersion, message: `Versión de release no válida: ${tag}` };
    }
    if (compareVersions(currentVersion, version) < 0) {
        return {
            status: "available",
            currentVersion,
            release: {
                version,
                tag,
                notesUrl: `https://github.com/${REPOSITORY}/releases/tag/${tag}`,
            },
        };
    }
    return { status: "up_to_date", currentVersion, latestVersion: version };
}

/** Fetches the latest GitHub release for Curlbrew CLI. */
export async function checkCliUpdate(currentVersion: string, options?: { demo?: boolean }): Promise<CliUpdateCheckResult> {
    if (options?.demo) {
        await new Promise((resolve) => setTimeout(resolve, 420));
        return {
            status: "up_to_date",
            currentVersion,
            latestVersion: currentVersion,
        };
    }
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), 8000);
    try {
        const res = await fetch(RELEASES_API_URL, {
            signal: controller.signal,
            headers: {
                Accept: "application/vnd.github+json",
                "User-Agent": `curlbrew-cli/${currentVersion}`,
            },
        });
        if (res.status === 404) {
            return { status: "up_to_date", currentVersion, latestVersion: null };
        }
        if (!res.ok) {
            return { status: "error", currentVersion, message: `GitHub respondió HTTP ${res.status}.` };
        }
        const text = await res.text();
        return parseLatestCliRelease(text, currentVersion);
    } catch (err) {
        const msg = err instanceof Error && err.name === "AbortError"
            ? "Tiempo de espera agotado al consultar GitHub."
            : err instanceof Error
              ? err.message
              : String(err);
        return { status: "error", currentVersion, message: msg };
    } finally {
        clearTimeout(timer);
    }
}
