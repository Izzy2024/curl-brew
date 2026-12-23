import { setClipboard } from "@zenbu-labs/pixel";
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import {
    emptyScanSnapshot,
    isSudoAuthFailedError,
    isSudoAuthRequiredError,
    planNeedsSudo,
    type ActionSpec,
    type BackendClient,
    type CurlInstallerStatus,
    type DownloadProgress,
    type EngineEvent,
    type InstalledPackage,
    type KindFilter,
    type LogEntry,
    type PackageDetails,
    type PackageKind,
    type PackageUpgrade,
    type PlanResult,
    type ProviderId,
    type RemotePackage,
    type ScanSnapshot,
    type SectionId,
    type SortMode,
} from "../core/types";
import { PROVIDER_IDS, SECTION, activeProviderIds, visibleSections } from "../core/categories";
import { arrangePackages, findUpgradeFor } from "../core/ordering";
import { truncate } from "../core/format";
import { checkCliUpdate, type CliReleaseInfo } from "../core/self_update";

function readCliVersion(): string {
    try {
        const raw = readFileSync(resolve(__dirname, "..", "..", "package.json"), "utf8");
        const parsed = JSON.parse(raw) as { version?: string };
        return typeof parsed.version === "string" && parsed.version ? parsed.version : "1.0.3";
    } catch {
        return "1.0.3";
    }
}

export const CLI_VERSION = readCliVersion();

export type CliUpdateState =
    | { status: "idle" }
    | { status: "checking" }
    | { status: "up_to_date"; latestVersion: string | null }
    | { status: "available"; release: CliReleaseInfo }
    | { status: "error"; message: string };

/** Longest list the right pane draws. */
export const MAX_ROWS = 150;
/** How long a double-press confirmation stays armed. */
const CONFIRM_MS = 7000;
/** Batch confirmations list multiple commands, so give plenty of time to review. */
const BATCH_CONFIRM_MS = 20000;
/** Log drawer keeps at most this many lines. */
const MAX_LOGS = 500;
/** Font zoom bounds relative to terminal basePx. */
export const MIN_ZOOM = 0.85;
export const MAX_ZOOM = 1.5;
export const DEFAULT_ZOOM = 1.12;

export interface StoreOptions {
    backend: BackendClient;
    demo: boolean;
    dryRun: boolean;
}

export interface RunningOp {
    title: string;
    stepIndex: number;
    totalSteps: number;
    currentDisplay: string;
    progress: DownloadProgress | null;
    color: [number, number, number];
}

export interface InstallModal {
    provider: ProviderId;
    query: string;
    busy: boolean;
    searched: boolean;
    results: RemotePackage[];
    row: number;
    error: string | null;
}

export interface PasswordModal {
    action: ActionSpec;
    plan: PlanResult;
    title: string;
    value: string;
    busy: boolean;
    error: string | null;
}

export interface Confirm {
    /** Key that must be pressed again to fire, e.g. "u:homebrew\tformula\tjq". */
    key: string;
    action: ActionSpec;
    plan: PlanResult;
}

export interface ErrorBanner {
    title: string;
    message: string;
    suggestedCommands: string[];
}

export interface RichLogEntry extends LogEntry {
    is_progress?: boolean;
}

export interface StoreState {
    scan: ScanSnapshot;
    /** 0..1 progress while scanning providers, installers & upgrades. */
    scanStep: number;
    selected: SectionId;
    selectedIds: string[];
    hover: SectionId | null;
    pane: "sidebar" | "list";
    row: number;
    filter: string;
    filterMode: boolean;
    updatesOnly: boolean;
    sort: SortMode;
    kindFilter: KindFilter;
    details: Record<string, PackageDetails | "pending" | { error: string }>;
    installModal: InstallModal | null;
    passwordModal: PasswordModal | null;
    confirm: Confirm | null;
    running: RunningOp | null;
    active: SectionId | null;
    logOpen: boolean;
    logs: RichLogEntry[];
    lastError: ErrorBanner | null;
    cliVersion: string;
    cliUpdate: CliUpdateState;
    completedCount: number;
    zoom: number;
    note: string | null;
}

export type RowItem =
    | { kind: "upgrade"; upgrade: PackageUpgrade }
    | { kind: "package"; pkg: InstalledPackage }
    | { kind: "installer"; installer: CurlInstallerStatus };

interface ScanHandle {
    cancel(): void;
    done: Promise<void>;
}

interface ExecuteHandle {
    cancel(): void;
    done: Promise<{ succeeded: boolean; cancelled: boolean; summary: string }>;
}

const SORTS: SortMode[] = ["updatesFirst", "name", "version"];
const KIND_ORDER: PackageKind[] = [
    "formula",
    "cask",
    "globalPackage",
    "tool",
    "systemPackage",
    "flatpak",
];
const GREEN_RGB: [number, number, number] = [74, 222, 128];

/**
 * How a URL is handed to the desktop: `open` on macOS, `xdg-open` on Linux.
 *
 * Pure and exported so the choice is testable without spawning anything.
 */
export function openCommandForPlatform(platform: string = process.platform): string {
    return platform === "darwin" ? "open" : "xdg-open";
}

function isProvider(id: SectionId): id is ProviderId {
    return PROVIDER_IDS.includes(id as ProviderId);
}

function message(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
}

/**
 * Extracts backtick-quoted commands (like `brew trust --cask ...`) from error text,
 * mirroring `extract_suggested_commands` in Curlbrew desktop (`overview.rs`).
 *
 * A `sudo -n` failure (the engine never prompts, so a password request arrives as
 * an error) gets `sudo -v` first, so the user can cache the credential and retry.
 */
export function extractSuggestedCommands(error: string): string[] {
    const commands: string[] = [];
    const prefixes = ["brew ", "npm ", "pnpm ", "bun ", "sudo "];
    let rest = error;
    while (true) {
        const start = rest.indexOf("`");
        if (start < 0) break;
        const after = rest.slice(start + 1);
        const end = after.indexOf("`");
        if (end < 0) break;
        const candidate = after.slice(0, end).trim();
        if (
            prefixes.some((p) => candidate.startsWith(p)) &&
            !candidate.includes("\n") &&
            !candidate.includes("\r") &&
            !commands.includes(candidate)
        ) {
            commands.push(candidate);
        }
        rest = after.slice(end + 1);
    }
    if (needsSudoCredential(error)) commands.unshift("sudo -v");
    return commands.slice(0, 2);
}

/** True when the error text is `sudo -n` refusing to run without a password. */
export function needsSudoCredential(error: string): boolean {
    const lower = error.toLowerCase();
    return (
        lower.includes("a password is required") ||
        lower.includes("password is required") ||
        lower.includes("terminal is required") ||
        lower.includes("sudo: a password")
    );
}

function pkgFromUpgrade(u: PackageUpgrade): InstalledPackage {
    return { id: u.id, name: u.name, version: u.installed_version, provider: u.provider, kind: u.kind, summary: "", location: null };
}

function actionSection(action: ActionSpec): SectionId | null {
    switch (action.kind) {
        case "upgrade_all":
            return action.provider ?? "overview";
        case "upgrade_selected":
            return "overview";
        case "curl_install":
        case "curl_uninstall":
            return "installers";
        default:
            return action.provider ?? null;
    }
}

function sectionColor(section: SectionId | null): [number, number, number] {
    if (!section || section === "overview") return GREEN_RGB;
    return SECTION[section].color;
}

/** Zero external state libraries: get + subscribe feed React's useSyncExternalStore. */
export class Store {
    readonly options: StoreOptions;
    private backend: BackendClient;
    private state: StoreState = {
        scan: emptyScanSnapshot(),
        scanStep: 0,
        selected: "homebrew",
        selectedIds: [],
        hover: null,
        pane: "sidebar",
        row: 0,
        filter: "",
        filterMode: false,
        updatesOnly: false,
        sort: "updatesFirst",
        kindFilter: "all",
        details: {},
        installModal: null,
        passwordModal: null,
        confirm: null,
        running: null,
        active: null,
        logOpen: false,
        logs: [],
        lastError: null,
        cliVersion: CLI_VERSION,
        cliUpdate: { status: "idle" },
        completedCount: 0,
        zoom: DEFAULT_ZOOM,
        note: null,
    };
    private listeners = new Set<() => void>();
    private scanHandle: ScanHandle | null = null;
    private executeHandle: ExecuteHandle | null = null;
    private confirmTimer: ReturnType<typeof setTimeout> | undefined;
    private enrichScheduled = false;
    private firstScan = true;
    /** Wired by the top dot-matrix progress bar for particle bursts on completion. */
    onBurst: ((color: [number, number, number], atFraction?: number) => void) | null = null;

    constructor(options: StoreOptions) {
        this.options = options;
        this.backend = options.backend;
    }

    get = (): StoreState => this.state;

    subscribe = (listener: () => void): (() => void) => {
        this.listeners.add(listener);
        return () => {
            this.listeners.delete(listener);
        };
    };

    private set(patch: Partial<StoreState>) {
        const before = this.state;
        this.state = { ...this.state, ...patch };
        for (const listener of this.listeners) listener();
        if (
            before.selected !== this.state.selected ||
            before.row !== this.state.row ||
            before.scan !== this.state.scan ||
            before.filter !== this.state.filter ||
            before.updatesOnly !== this.state.updatesOnly ||
            before.kindFilter !== this.state.kindFilter ||
            before.sort !== this.state.sort ||
            before.installModal !== this.state.installModal
        ) {
            this.scheduleEnrich();
        }
    }

    // ---- zoom ----------------------------------------------------------------

    adjustZoom(delta: number) {
        const next = Math.round(Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, this.state.zoom + delta)) * 100) / 100;
        if (next !== this.state.zoom) {
            this.set({ zoom: next, note: `Tamaño de letra: ${Math.round(next * 100)}%` });
        }
    }

    resetZoom() {
        this.set({ zoom: DEFAULT_ZOOM, note: `Tamaño de letra: ${Math.round(DEFAULT_ZOOM * 100)}%` });
    }

    // ---- scanning ------------------------------------------------------------

    rescan() {
        if (this.state.running) return;
        this.scanHandle?.cancel();
        this.scanHandle = null;
        this.clearConfirm();
        this.set({
            scan: emptyScanSnapshot(),
            scanStep: 0.05,
            details: {},
            row: 0,
            lastError: null,
            note: null,
            installModal: null,
            passwordModal: null,
        });
        let handle: ScanHandle | null = null;
        handle = this.backend.scan((event) => {
            // Demo can emit its first frame before scan() returns its handle.
            if (handle === null || this.scanHandle === handle) this.onScanEvent(event);
        });
        this.scanHandle = handle;
        void handle.done.then(() => {
            if (this.scanHandle === handle) this.scanHandle = null;
        });
    }

    private onScanEvent(event: EngineEvent) {
        const scan = this.state.scan;
        switch (event.event) {
            case "hello": {
                // The engine announces the managers this machine has; keep only the
                // ones this build knows about, in canonical order.
                const providers = PROVIDER_IDS.filter((id) => event.providers.includes(id));
                this.set({ scan: { ...scan, providers } });
                break;
            }
            case "scan_progress": {
                let step = this.state.scanStep;
                if (event.stage === "providers") {
                    const managers = activeProviderIds(this.state.scan);
                    const idx = managers.indexOf(event.current as ProviderId);
                    step =
                        idx >= 0
                            ? 0.1 + (idx / Math.max(1, managers.length)) * 0.5
                            : Math.min(0.6, step + 0.1);
                } else if (event.stage === "installers") {
                    step = 0.72;
                } else if (event.stage === "upgrades") {
                    step = Math.min(0.95, Math.max(0.8, step + 0.04));
                }
                this.set({ scan: { ...scan, phase: "scanning", current: event.current }, scanStep: step });
                break;
            }
            case "provider_snapshot": {
                const snapshots = { ...scan.snapshots, [event.snapshot.id]: event.snapshot };
                const patch: Partial<StoreState> = { scan: { ...scan, snapshots } };
                if (event.snapshot.load_error) {
                    patch.lastError = {
                        title: `Error leyendo ${event.snapshot.name}`,
                        message: event.snapshot.load_error,
                        suggestedCommands: extractSuggestedCommands(event.snapshot.load_error),
                    };
                }
                this.set(patch);
                break;
            }
            case "packages":
                this.set({ scan: { ...scan, packages: { ...scan.packages, [event.provider]: event.items } } });
                break;
            case "installers":
                this.set({ scan: { ...scan, installers: event.items } });
                break;
            case "upgrades": {
                const upgrades: Record<string, PackageUpgrade> = {};
                for (const item of event.items) upgrades[item.id] = item;
                this.set({ scan: { ...scan, upgrades } });
                break;
            }
            case "scan_done": {
                const updates = Object.keys(scan.upgrades).length;
                const finished: ScanSnapshot = { ...scan, phase: "done", current: null };
                // A manager that is not on this machine cannot stay selected.
                const sections = visibleSections(finished).map((section) => section.id);
                const fallback = activeProviderIds(finished)[0] ?? "homebrew";
                let selected = this.state.selected;
                if (this.firstScan) {
                    selected = updates > 0 ? "overview" : fallback;
                } else if (!sections.includes(selected)) {
                    selected = "overview";
                }
                this.firstScan = false;
                this.set({
                    scan: finished,
                    scanStep: 1,
                    selected,
                    row: 0,
                    selectedIds: this.state.selectedIds.filter((id) =>
                        Object.prototype.hasOwnProperty.call(scan.upgrades, id),
                    ),
                });
                break;
            }
            case "error":
                this.set({
                    scan: { ...scan, errors: [...scan.errors, event.message] },
                    lastError: {
                        title: "Error al escanear",
                        message: event.message,
                        suggestedCommands: extractSuggestedCommands(event.message),
                    },
                });
                break;
            default:
                break;
        }
    }

    // ---- moving around -------------------------------------------------------

    setHover(hover: SectionId | null) {
        if (hover !== this.state.hover) this.set({ hover });
    }

    select(id: SectionId, pane: "sidebar" | "list" = this.state.pane) {
        this.clearConfirm();
        if (id === this.state.selected) {
            if (pane !== this.state.pane) this.set({ pane });
            return;
        }
        // Reset per-manager kind filter on switch, matching desktop AppState::select_section.
        const nextKind: KindFilter = "all";
        const nextUpdatesOnly = !isProvider(id) ? false : this.state.updatesOnly;
        this.set({ selected: id, row: 0, pane, kindFilter: nextKind, updatesOnly: nextUpdatesOnly });
    }

    moveSection(delta: number) {
        const sections = visibleSections(this.state.scan);
        const index = sections.findIndex((s) => s.id === this.state.selected);
        const next = sections[Math.max(0, Math.min(sections.length - 1, index + delta))];
        if (next) this.select(next.id, "sidebar");
    }

    setPane(pane: "sidebar" | "list") {
        if (pane === "list" && this.entries().length === 0) return;
        if (pane !== this.state.pane) this.set({ pane });
    }

    /** What the right pane lists right now, in draw order, capped at `MAX_ROWS`. */
    entries(state: StoreState = this.state): RowItem[] {
        return this.entriesInfo(state).rows;
    }

    /**
     * The drawn rows plus how many the list holds: the pane shows at most
     * `MAX_ROWS`, so the interface can say "Mostrando 150 de N" instead of
     * silently hiding the rest.
     */
    entriesInfo(state: StoreState = this.state): { rows: RowItem[]; total: number; hidden: number } {
        const all = this.allEntries(state);
        const rows = all.slice(0, MAX_ROWS);
        return { rows, total: all.length, hidden: Math.max(0, all.length - rows.length) };
    }

    /** Rows still hidden behind `MAX_ROWS` for the current section. */
    hiddenRowCount(state: StoreState = this.state): number {
        return this.entriesInfo(state).hidden;
    }

    /** Every row of the current section, before the `MAX_ROWS` cut. */
    private allEntries(state: StoreState): RowItem[] {
        const { scan, selected } = state;
        if (selected === "overview") {
            const order = new Map(PROVIDER_IDS.map((id) => [id, PROVIDER_IDS.indexOf(id)]));
            const q = state.filter.trim().toLowerCase();
            return Object.values(scan.upgrades)
                .filter((u) => q.length === 0 || u.name.toLowerCase().includes(q) || u.provider.toLowerCase().includes(q))
                .sort((a, b) => (order.get(a.provider) ?? 99) - (order.get(b.provider) ?? 99) || a.name.localeCompare(b.name))
                .map((upgrade) => ({ kind: "upgrade" as const, upgrade }));
        }
        if (selected === "installers") {
            const query = state.filter.trim().toLowerCase();
            return scan.installers
                .filter((i) => query.length === 0 || i.name.toLowerCase().includes(query) || i.summary.toLowerCase().includes(query))
                .map((installer) => ({ kind: "installer" as const, installer }));
        }
        const arranged = arrangePackages(scan.packages[selected] ?? [], scan.upgrades, {
            query: state.filter,
            updatesOnly: state.updatesOnly,
            kindFilter: state.kindFilter,
            sort: state.sort,
        });
        return arranged.map((pkg) => ({ kind: "package" as const, pkg }));
    }

    moveRow(delta: number) {
        const count = this.entries().length;
        if (count === 0) return;
        const row = Math.max(0, Math.min(count - 1, this.state.row + delta));
        if (row !== this.state.row) {
            this.clearConfirm();
            this.set({ row });
        }
    }

    setRow(row: number) {
        if (row !== this.state.row) this.clearConfirm();
        this.set({ row, pane: "list" });
    }

    toggleSelect() {
        if (this.state.running || this.state.scan.phase !== "done" || this.state.pane !== "list") return;
        const item = this.entries()[this.state.row];
        if (!item || item.kind === "installer") return;
        const pkg = item.kind === "package" ? item.pkg : pkgFromUpgrade(item.upgrade);
        const upgrade = findUpgradeFor(pkg, this.state.scan.upgrades);
        if (!upgrade) {
            this.set({ note: "Solo se pueden marcar paquetes con actualización pendiente." });
            return;
        }
        const exists = this.state.selectedIds.includes(upgrade.id);
        const selectedIds = exists
            ? this.state.selectedIds.filter((id) => id !== upgrade.id)
            : [...this.state.selectedIds, upgrade.id];
        this.clearConfirm();
        this.set({
            selectedIds,
            note:
                selectedIds.length === 0
                    ? "Selección limpiada."
                    : `${selectedIds.length} ${selectedIds.length === 1 ? "paquete seleccionado" : "paquetes seleccionados"}`,
        });
    }

    clearSelection() {
        if (this.state.selectedIds.length === 0) return;
        this.clearConfirm();
        this.set({ selectedIds: [], note: "Selección limpiada." });
    }

    /** `←`/`h`/`Esc`: unwinds confirm, error banner, filter, then back to sidebar. */
    back() {
        if (this.state.confirm) return this.clearConfirm();
        if (this.state.lastError) return this.dismissError();
        if (this.state.filterMode || this.state.filter) return this.cancelFilter();
        this.set({ pane: "sidebar" });
    }

    // ---- filter / sort / kind / log / error ----------------------------------

    startFilter() {
        this.clearConfirm();
        this.set({ filterMode: true, pane: "list" });
    }

    typeFilter(text: string) {
        this.set({ filter: text, row: 0 });
    }

    commitFilter() {
        if (this.state.filterMode) this.set({ filterMode: false, row: 0 });
    }

    cancelFilter() {
        this.set({ filter: "", filterMode: false, row: 0 });
    }

    toggleUpdatesOnly() {
        this.clearConfirm();
        this.set({ updatesOnly: !this.state.updatesOnly, row: 0 });
    }

    cycleSort() {
        const next = SORTS[(SORTS.indexOf(this.state.sort) + 1) % SORTS.length];
        this.set({ sort: next, row: 0 });
    }

    cycleKindFilter() {
        const { kindFilter, selected } = this.state;
        const kinds = ["all", ...arrangeKinds(this, selected)].flat();
        const next = kinds[(kinds.indexOf(kindFilter) + 1) % kinds.length] as KindFilter;
        this.set({ kindFilter: next, row: 0 });
    }

    toggleLog() {
        this.set({ logOpen: !this.state.logOpen });
    }

    clearLogs() {
        this.set({ logs: [], note: "Registro limpiado." });
    }

    dismissError() {
        if (this.state.lastError) this.set({ lastError: null });
    }

    /** Active error text available to copy (error banner, provider load_error, detail error, or error log lines). */
    activeErrorText(): string | null {
        if (this.state.lastError) return this.state.lastError.message;
        if (isProvider(this.state.selected)) {
            const snap = this.state.scan.snapshots[this.state.selected];
            if (snap?.load_error) return snap.load_error;
        }
        const item = this.entries()[this.state.row];
        if (item && item.kind !== "installer") {
            const id = item.kind === "package" ? item.pkg.id : item.upgrade.id;
            const detail = this.state.details[id];
            if (detail && detail !== "pending" && "error" in detail) return detail.error;
        }
        const errLogs = this.state.logs.filter((l) => l.is_error).map((l) => l.text);
        if (errLogs.length > 0) return errLogs.join("\n");
        return null;
    }

    copyError(text?: string) {
        const content = text ?? this.activeErrorText();
        if (!content) {
            this.set({ note: "No hay ningún error para copiar." });
            return;
        }
        setClipboard(content);
        this.set({ note: "Error copiado al portapapeles." });
    }

    copyLog() {
        if (this.state.logs.length === 0) {
            this.set({ note: "El registro está vacío." });
            return;
        }
        setClipboard(this.state.logs.map((l) => l.text).join("\n"));
        this.set({ note: `Registro copiado (${this.state.logs.length} líneas).` });
    }

    copyText(text: string, label = "Copiado al portapapeles.") {
        setClipboard(text);
        this.set({ note: label });
    }

    // ---- lazy details -----------------------------------------------------------

    private scheduleEnrich() {
        if (this.enrichScheduled) return;
        this.enrichScheduled = true;
        setTimeout(() => {
            this.enrichScheduled = false;
            this.enrich();
        }, 120);
    }

    private enrich() {
        const state = this.state;
        if (state.installModal || state.filterMode) return;
        const item = this.entries()[state.row];
        if (!item) return;
        const pkg = item.kind === "package" ? item.pkg : item.kind === "upgrade" ? pkgFromUpgrade(item.upgrade) : null;
        if (!pkg || state.details[pkg.id]) return;
        this.set({ details: { ...state.details, [pkg.id]: "pending" } });
        this.backend
            .details(pkg)
            .then((details) => this.setDetail(pkg.id, details))
            .catch((e) => this.setDetail(pkg.id, { error: message(e) }));
    }

    private setDetail(id: string, detail: PackageDetails | { error: string }) {
        this.set({ details: { ...this.state.details, [id]: detail } });
    }

    // ---- double-press confirmation -----------------------------------------------

    private arm(confirm: Confirm) {
        this.clearConfirm();
        this.set({ confirm });
        const ttl = confirm.key.startsWith("U:") ? BATCH_CONFIRM_MS : CONFIRM_MS;
        this.confirmTimer = setTimeout(() => {
            this.confirmTimer = undefined;
            if (this.state.confirm) this.set({ confirm: null });
        }, ttl);
    }

    clearConfirm() {
        if (this.confirmTimer) {
            clearTimeout(this.confirmTimer);
            this.confirmTimer = undefined;
        }
        if (this.state.confirm) this.set({ confirm: null });
    }

    private async planAction(action: ActionSpec, key: string) {
        this.set({ lastError: null });
        try {
            const plan = await this.backend.plan(action);
            if (plan.commands.length === 0) {
                this.set({ note: "No hay nada que ejecutar." });
                return;
            }
            this.arm({ key, action, plan });
        } catch (e) {
            const err = message(e);
            this.set({
                note: `Error al planificar: ${truncate(err, 90)}`,
                lastError: { title: "No se pudo planificar", message: err, suggestedCommands: extractSuggestedCommands(err) },
            });
        }
    }

    private armed(key: string): Confirm | null {
        const confirm = this.state.confirm;
        if (confirm && confirm.key === key) {
            this.clearConfirm();
            return confirm;
        }
        return null;
    }

    // ---- upgrade / uninstall / install ---------------------------------------------

    upgrade(row = this.state.row) {
        if (this.state.running || this.state.scan.phase !== "done") return;
        if (this.state.selectedIds.length > 0) {
            const selected = Object.values(this.state.scan.upgrades)
                .filter((upgrade) => this.state.selectedIds.includes(upgrade.id))
                .sort(
                    (left, right) =>
                        PROVIDER_IDS.indexOf(left.provider) - PROVIDER_IDS.indexOf(right.provider) ||
                        KIND_ORDER.indexOf(left.kind) - KIND_ORDER.indexOf(right.kind) ||
                        left.name.toLowerCase().localeCompare(right.name.toLowerCase()) ||
                        left.name.localeCompare(right.name),
                );
            if (selected.length === 0) {
                this.clearSelection();
                this.set({ note: "La selección ya no tiene actualizaciones pendientes." });
                return;
            }
            const items = selected.map((upgrade) => ({
                provider: upgrade.provider,
                pkg_kind: upgrade.kind,
                name: upgrade.name,
            }));
            const key = "U:selected";
            const armed = this.armed(key);
            if (armed) {
                void this.run(armed.action, armed.plan, `Actualizando ${items.length} seleccionados`);
                return;
            }
            void this.planAction({ kind: "upgrade_selected", items }, key);
            return;
        }
        const item = this.entries()[row];
        if (!item) return;
        if (item.kind === "installer") return this.installInstaller(item.installer);
        const pkg = item.kind === "package" ? item.pkg : pkgFromUpgrade(item.upgrade);
        const upgrade = findUpgradeFor(pkg, this.state.scan.upgrades);
        if (upgrade?.pinned) {
            this.set({ note: `${pkg.name} está fijado (pinned); actualízalo manualmente.` });
            return;
        }
        const targetName = upgrade?.name ?? pkg.name;
        const key = `u:${pkg.id}`;
        const armed = this.armed(key);
        if (armed) {
            void this.run(armed.action, armed.plan, `Actualizando ${targetName}`);
            return;
        }
        void this.planAction({ kind: "upgrade", provider: pkg.provider, pkg_kind: pkg.kind, name: targetName }, key);
    }

    /** Executes whatever confirmation is currently armed (used by Enter / confirm button). */
    confirmArmed() {
        const confirm = this.state.confirm;
        if (!confirm || this.state.running) return;
        this.clearConfirm();
        void this.run(confirm.action, confirm.plan, confirm.plan.title || "Ejecutando");
    }

    upgradeAll(forceGlobal = false) {
        if (this.state.running || this.state.scan.phase !== "done") return;
        const provider = !forceGlobal && isProvider(this.state.selected) ? this.state.selected : null;
        const total = provider ? providerUpdates(this.state.scan, provider) : Object.keys(this.state.scan.upgrades).length;
        if (total === 0) {
            this.set({ note: provider ? `Sin actualizaciones pendientes en ${SECTION[provider].name}.` : "Todo está al día." });
            return;
        }
        const key = `U:${provider ?? "all"}`;
        const armed = this.armed(key);
        if (armed) {
            void this.run(armed.action, armed.plan, provider ? `Actualizando ${SECTION[provider].name}` : `Actualizando todo (${total})`);
            return;
        }
        void this.planAction({ kind: "upgrade_all", provider }, key);
    }

    uninstall(row = this.state.row) {
        if (this.state.running || this.state.scan.phase !== "done") return;
        const item = this.entries()[row];
        if (!item) return;
        if (item.kind === "installer") {
            const installer = item.installer;
            if (!installer.uninstall_command) {
                this.set({ note: `${installer.name} no tiene desinstalador oficial.` });
                return;
            }
            const key = `d:${installer.id}`;
            const armed = this.armed(key);
            if (armed) {
                void this.run(armed.action, armed.plan, `Desinstalando ${installer.name}`);
                return;
            }
            void this.planAction({ kind: "curl_uninstall", installer_id: installer.id }, key);
            return;
        }
        const pkg = item.kind === "package" ? item.pkg : pkgFromUpgrade(item.upgrade);
        const key = `d:${pkg.id}`;
        const armed = this.armed(key);
        if (armed) {
            void this.run(armed.action, armed.plan, `Desinstalando ${pkg.name}`);
            return;
        }
        void this.planAction({ kind: "uninstall", provider: pkg.provider, pkg_kind: pkg.kind, name: pkg.name }, key);
    }

    installInstaller(installer: CurlInstallerStatus) {
        if (this.state.running) return;
        if (installer.installed) {
            this.set({ note: `${installer.name} ya está instalado.` });
            return;
        }
        const key = `i:${installer.id}`;
        const armed = this.armed(key);
        if (armed) {
            void this.run(armed.action, armed.plan, `Instalando ${installer.name}`);
            return;
        }
        void this.planAction({ kind: "curl_install", installer_id: installer.id }, key);
    }

    openInstall() {
        const { selected, scan } = this.state;
        if (!isProvider(selected)) return;
        const snapshot = scan.snapshots[selected];
        if (snapshot && snapshot.status === "missing") {
            this.set({ note: `${snapshot.name} no está instalado.` });
            return;
        }
        if (this.state.running) return;
        this.clearConfirm();
        this.set({
            installModal: { provider: selected, query: "", busy: false, searched: false, results: [], row: 0, error: null },
            pane: "list",
        });
    }

    typeInstallQuery(text: string) {
        const modal = this.state.installModal;
        if (modal) this.set({ installModal: { ...modal, query: text, searched: false } });
    }

    moveInstallRow(delta: number) {
        const modal = this.state.installModal;
        if (!modal || modal.results.length === 0) return;
        this.clearConfirm();
        this.set({ installModal: { ...modal, row: Math.max(0, Math.min(modal.results.length - 1, modal.row + delta)) } });
    }

    closeInstall() {
        if (this.state.installModal) this.set({ installModal: null, confirm: null });
    }

    async installEnter() {
        const modal = this.state.installModal;
        if (!modal || modal.busy || this.state.running) return;
        if (!modal.searched || modal.results.length === 0) return this.installSearch(modal);
        const pick = modal.results[modal.row];
        if (!pick) return;
        const key = `enter:${pick.id}`;
        const armed = this.armed(key);
        if (armed) {
            const action = armed.action;
            this.set({ installModal: null });
            void this.run(action, armed.plan, `Instalando ${pick.name}`);
            return;
        }
        this.set({ installModal: { ...modal, busy: true } });
        try {
            await this.planAction({ kind: "install", provider: pick.provider, pkg_kind: pick.kind, name: pick.name }, key);
        } finally {
            const current = this.state.installModal;
            if (current) this.set({ installModal: { ...current, busy: false } });
        }
    }

    private async installSearch(modal: InstallModal) {
        const query = modal.query.trim();
        if (query.length === 0) return;
        this.set({ installModal: { ...modal, busy: true, error: null } });
        try {
            const results = await this.backend.search(modal.provider, query);
            const current = this.state.installModal;
            if (!current || current.provider !== modal.provider) return;
            this.set({ installModal: { ...current, busy: false, searched: true, results, row: 0 } });
        } catch (e) {
            const err = message(e);
            const current = this.state.installModal;
            if (current) this.set({ installModal: { ...current, busy: false, error: truncate(err, 120) } });
            this.set({ lastError: { title: "Error al buscar", message: err, suggestedCommands: extractSuggestedCommands(err) } });
        }
    }

    // ---- sudo password modal --------------------------------------------------

    typePassword(value: string) {
        const modal = this.state.passwordModal;
        if (!modal || modal.busy) return;
        this.set({ passwordModal: { ...modal, value, error: null } });
    }

    cancelPassword() {
        const modal = this.state.passwordModal;
        if (!modal) return;
        if (this.state.running) this.executeHandle?.cancel();
        this.set({ passwordModal: null, note: "Autenticación cancelada." });
    }

    async submitPassword() {
        const modal = this.state.passwordModal;
        if (!modal || modal.busy || this.state.running) return;
        if (modal.value.length === 0) {
            this.set({
                passwordModal: { ...modal, error: "Escribe tu contraseña de administrador." },
            });
            return;
        }
        const secret = modal.value;
        // Clear the secret from React/store state immediately before handing it to the engine.
        this.set({
            passwordModal: { ...modal, value: "", busy: true, error: null },
        });
        await this.run(modal.action, modal.plan, modal.title, secret);
    }

    // ---- execution ------------------------------------------------------------

    private async run(action: ActionSpec, plan: PlanResult, title: string, sudoPassword?: string) {
        if (this.state.running) return;
        const expected = plan.commands.map((c) => c.display);
        const sec = actionSection(action);
        const color = sectionColor(sec);
        const errorLines: string[] = [];
        const previousLogs = this.state.logs;
        const previousLogOpen = this.state.logOpen;
        const deferLogsUntilStart = planNeedsSudo(plan) && !this.options.dryRun;
        let stepsStarted = 0;

        this.set({
            running: {
                title: plan.title || title,
                stepIndex: 0,
                totalSteps: Math.max(1, plan.commands.length),
                currentDisplay: expected[0] ?? "",
                progress: null,
                color,
            },
            active: sec,
            confirm: null,
            lastError: null,
            note: null,
            ...(deferLogsUntilStart
                ? {}
                : {
                      logOpen: true,
                      logs: expected.map((cmd) => ({ text: `$ ${cmd}`, is_error: false })),
                  }),
        });
        const handle = this.backend.execute(
            action,
            expected,
            this.options.dryRun,
            (event) => {
                if (event.event === "op_started") {
                    stepsStarted += 1;
                    if (stepsStarted === 1 && deferLogsUntilStart) {
                        this.set({
                            passwordModal: null,
                            logOpen: true,
                            logs: expected.map((cmd) => ({ text: `$ ${cmd}`, is_error: false })),
                        });
                    }
                }
                this.onOpEvent(event, errorLines, deferLogsUntilStart && stepsStarted === 0);
            },
            sudoPassword,
        );
        this.executeHandle = handle;
        let outcome: { succeeded: boolean; cancelled: boolean; summary: string };
        try {
            outcome = await handle.done;
        } catch (e) {
            outcome = { succeeded: false, cancelled: false, summary: message(e) };
        }
        if (this.executeHandle === handle) this.executeHandle = null;
        if (this.state.active !== null || this.state.running !== null) this.set({ running: null, active: null });

        if (outcome.succeeded && !outcome.cancelled) {
            this.set({
                passwordModal: null,
                completedCount: this.state.completedCount + Math.max(1, plan.commands.length),
            });
            this.onBurst?.(GREEN_RGB, 1);
            if (this.options.dryRun) {
                this.set({ note: "Simulación (--dry-run): no se ejecutó nada." });
            } else if (this.options.demo) {
                this.applyDemoEffect(action);
                this.set({
                    note: `${title} completado (demo).`,
                    selectedIds: this.state.selectedIds.filter((id) =>
                        Object.prototype.hasOwnProperty.call(this.state.scan.upgrades, id),
                    ),
                });
            } else {
                this.set({ note: `${title} completado.` });
                this.rescan();
            }
        } else if (outcome.cancelled) {
            this.set({ passwordModal: null, note: "Operación cancelada." });
        } else {
            const fullError = errorLines.length > 0 ? errorLines.join("\n") : outcome.summary || `${title} falló.`;
            if (stepsStarted === 0 && sudoPassword === undefined && isSudoAuthRequiredError(fullError)) {
                this.set({
                    logs: previousLogs,
                    logOpen: previousLogOpen,
                    lastError: null,
                    note: null,
                    passwordModal: {
                        action,
                        plan,
                        title: plan.title || title,
                        value: "",
                        busy: false,
                        error: null,
                    },
                });
                return;
            }
            if (
                stepsStarted === 0 &&
                sudoPassword !== undefined &&
                (isSudoAuthFailedError(fullError) || isSudoAuthRequiredError(fullError))
            ) {
                this.set({
                    logs: previousLogs,
                    logOpen: previousLogOpen,
                    lastError: null,
                    note: null,
                    passwordModal: {
                        action,
                        plan,
                        title: plan.title || title,
                        value: "",
                        busy: false,
                        error: "Contraseña incorrecta. Inténtalo de nuevo.",
                    },
                });
                return;
            }
            this.set({
                passwordModal: null,
                lastError: {
                    title: `${title} falló`,
                    message: fullError,
                    suggestedCommands: extractSuggestedCommands(fullError),
                },
                logOpen: true,
                note: "Falló la operación · pulsa e para copiar el error.",
            });
        }
    }

    private onOpEvent(event: EngineEvent, errorLines: string[], suppressAuthErrorLog = false) {
        const running = this.state.running;
        switch (event.event) {
            case "op_started":
                if (running) {
                    this.set({
                        running: {
                            ...running,
                            stepIndex: event.index,
                            totalSteps: event.total,
                            currentDisplay: event.display,
                            progress: null,
                        },
                    });
                }
                break;
            case "op_stdout":
                this.pushLog(event.text, false);
                break;
            case "op_stderr":
                if (event.is_error && event.text.trim()) errorLines.push(event.text.trim());
                this.pushLog(event.text, event.is_error);
                break;
            case "op_progress":
                if (running) this.set({ running: { ...running, progress: event.progress } });
                if (event.progress.cli_bar_line) this.upsertProgressLog(event.progress.cli_bar_line, event.progress.is_finished);
                break;
            case "op_step_done":
                if (event.succeeded && running) {
                    const frac = (event.index + 1) / Math.max(1, running.totalSteps);
                    this.onBurst?.(running.color, frac);
                } else if (!event.succeeded && event.failure) {
                    errorLines.push(event.failure);
                    this.pushLog(event.failure, true);
                }
                break;
            case "error":
                errorLines.push(event.message);
                if (
                    !(
                        suppressAuthErrorLog &&
                        (isSudoAuthRequiredError(event.message) || isSudoAuthFailedError(event.message))
                    )
                ) {
                    this.pushLog(event.message, true);
                }
                break;
            default:
                break;
        }
    }

    private pushLog(text: string, error: boolean) {
        if (!text) return;
        const lines = text.split(/\r?\n/).filter((l) => l.trim().length > 0);
        if (lines.length === 0) return;
        const logs = [...this.state.logs];
        for (const l of lines) logs.push({ text: truncate(l, 400), is_error: error, is_progress: false });
        if (logs.length > MAX_LOGS) logs.splice(0, logs.length - MAX_LOGS);
        this.set({ logs });
    }

    /** Rewrites the active progress line in-place, matching desktop AppState::upsert_progress_log. */
    private upsertProgressLog(text: string, finalize: boolean) {
        const logs = [...this.state.logs];
        const last = logs[logs.length - 1];
        if (last && last.is_progress) {
            logs[logs.length - 1] = { text: truncate(text, 400), is_error: false, is_progress: !finalize };
        } else {
            logs.push({ text: truncate(text, 400), is_error: false, is_progress: !finalize });
            if (logs.length > MAX_LOGS) logs.splice(0, logs.length - MAX_LOGS);
        }
        this.set({ logs });
    }

    cancelRunning() {
        this.executeHandle?.cancel();
        this.scanHandle?.cancel();
    }

    // ---- demo bookkeeping ---------------------------------------------------------

    private applyDemoEffect(action: ActionSpec) {
        const scan = this.state.scan;
        if (action.kind === "upgrade_selected") {
            const upgrades = { ...scan.upgrades };
            const packages = { ...scan.packages };
            for (const item of action.items) {
                const id = `${item.provider}\t${item.pkg_kind}\t${item.name}`;
                const availableVersion = upgrades[id]?.available_version;
                delete upgrades[id];
                const provider = item.provider as ProviderId;
                packages[provider] = (packages[provider] ?? []).map((pkg) =>
                    pkg.id === id ? { ...pkg, version: availableVersion ?? pkg.version } : pkg,
                );
            }
            this.set({ scan: { ...scan, packages, upgrades } });
            return;
        }
        if (action.kind === "upgrade_all") {
            const providers = action.provider ? [action.provider] : PROVIDER_IDS;
            const upgrades = { ...scan.upgrades };
            const packages = { ...scan.packages };
            for (const provider of providers) {
                packages[provider] = (packages[provider] ?? []).map((pkg) => {
                    const upgrade = upgrades[pkg.id];
                    if (!upgrade || upgrade.pinned) return pkg;
                    delete upgrades[pkg.id];
                    return { ...pkg, version: upgrade.available_version };
                });
            }
            this.set({ scan: { ...scan, packages, upgrades } });
            return;
        }
        if (action.kind === "upgrade" || action.kind === "uninstall") {
            const id = `${action.provider}\t${action.pkg_kind}\t${action.name}`;
            const upgrades = { ...scan.upgrades };
            const availableVersion = upgrades[id]?.available_version;
            delete upgrades[id];
            const packages = { ...scan.packages };
            const list = packages[action.provider] ?? [];
            if (action.kind === "uninstall") {
                packages[action.provider] = list.filter((pkg) => pkg.id !== id);
            } else {
                packages[action.provider] = list.map((pkg) => (pkg.id === id ? { ...pkg, version: availableVersion ?? pkg.version } : pkg));
            }
            this.set({ scan: { ...scan, packages, upgrades } });
            return;
        }
        if (action.kind === "install") {
            const id = `${action.provider}\t${action.pkg_kind}\t${action.name}`;
            const packages = { ...scan.packages };
            const list = packages[action.provider] ?? [];
            if (!list.some((pkg) => pkg.id === id)) {
                packages[action.provider] = [
                    { id, name: action.name, version: "installed", provider: action.provider, kind: action.pkg_kind, summary: "", location: null },
                    ...list,
                ];
            }
            this.set({ scan: { ...scan, packages } });
            return;
        }
        const installers = scan.installers.map((installer) =>
            installer.id === action.installer_id
                ? action.kind === "curl_install"
                    ? { ...installer, installed: true }
                    : { ...installer, installed: false, path: null, version: null }
                : installer,
        );
        this.set({ scan: { ...scan, installers } });
    }

    // ---- clipboard / urls -----------------------------------------------------------

    async copyCommand() {
        const armed = this.state.confirm;
        if (armed) {
            setClipboard(armed.plan.commands.map((c) => c.display).join("\n"));
            this.set({ note: "Comando copiado al portapapeles." });
            return;
        }
        const item = this.entries()[this.state.row];
        if (!item) return;
        let action: ActionSpec | null = null;
        if (item.kind === "installer") {
            action = item.installer.installed ? { kind: "curl_uninstall", installer_id: item.installer.id } : { kind: "curl_install", installer_id: item.installer.id };
        } else if (item.kind === "package" || item.kind === "upgrade") {
            const pkg = item.kind === "package" ? item.pkg : pkgFromUpgrade(item.upgrade);
            action = { kind: "upgrade", provider: pkg.provider, pkg_kind: pkg.kind, name: pkg.name };
        }
        if (!action) return;
        try {
            const plan = await this.backend.plan(action);
            if (plan.commands.length === 0) {
                this.set({ note: "No hay comando para copiar." });
                return;
            }
            setClipboard(plan.commands.map((c) => c.display).join("\n"));
            this.set({ note: "Comando copiado al portapapeles." });
        } catch (e) {
            this.set({ note: `No se pudo planificar: ${truncate(message(e), 90)}` });
        }
    }

    openLink(row = this.state.row) {
        const state = this.state;
        const item = this.entries()[row];
        if (!item) return;
        let url: string | null = null;
        if (item.kind === "installer") {
            url = item.installer.docs_url;
        } else {
            const pkg = item.kind === "package" ? item.pkg : pkgFromUpgrade(item.upgrade);
            const detail = state.details[pkg.id];
            url = detail && detail !== "pending" && !("error" in detail) ? detail.homepage : null;
        }
        if (!url || !/^https?:\/\//.test(url)) {
            this.set({ note: "Este paquete no tiene página web." });
            return;
        }
        if (this.options.demo) {
            this.set({ note: `Demo: abriría ${url}` });
            return;
        }
        const child = spawn(openCommandForPlatform(), [url], { stdio: "ignore", detached: true });
        child.unref();
        this.set({ note: `Abriendo ${url}` });
    }

    /** Checks GitHub Releases for a newer Curlbrew CLI version (separate from package updates). */
    async checkCliVersion() {
        if (this.state.cliUpdate.status === "checking") return;
        if (this.state.cliUpdate.status === "available") {
            this.openCliRelease(this.state.cliUpdate.release);
            return;
        }
        this.set({ cliUpdate: { status: "checking" }, note: "Comprobando versión de Curlbrew CLI…" });
        const result = await checkCliUpdate(this.state.cliVersion, { demo: this.options.demo });
        if (result.status === "available") {
            this.set({
                cliUpdate: { status: "available", release: result.release },
                note: `Curlbrew CLI v${result.release.version} disponible · pulsa v para abrir la release.`,
            });
        } else if (result.status === "up_to_date") {
            this.set({
                cliUpdate: { status: "up_to_date", latestVersion: result.latestVersion },
                note: `Curlbrew CLI v${this.state.cliVersion} ya está al día.`,
            });
        } else {
            this.set({
                cliUpdate: { status: "error", message: result.message },
                lastError: {
                    title: "Error comprobando versión de Curlbrew CLI",
                    message: result.message,
                    suggestedCommands: [],
                },
                note: "No se pudo comprobar la versión de Curlbrew CLI.",
            });
        }
    }

    openCliRelease(release: CliReleaseInfo) {
        if (this.options.demo) {
            this.set({ note: `Demo: abriría ${release.notesUrl}` });
            return;
        }
        const child = spawn(openCommandForPlatform(), [release.notesUrl], { stdio: "ignore", detached: true });
        child.unref();
        this.set({ note: `Abriendo release v${release.version} en el navegador.` });
    }

    stop() {
        this.scanHandle?.cancel();
        this.executeHandle?.cancel();
        this.clearConfirm();
        this.backend.close();
    }
}

function providerUpdates(scan: ScanSnapshot, provider: ProviderId): number {
    return Object.values(scan.upgrades).filter((u) => u.provider === provider).length;
}

function arrangeKinds(store: Store, selected: SectionId): KindFilter[] {
    if (!isProvider(selected)) return [];
    const seen = new Set<KindFilter>();
    for (const pkg of store.get().scan.packages[selected] ?? []) seen.add(pkg.kind);
    return Array.from(seen);
}
