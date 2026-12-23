import { Box, Text, useRect, type Color, type NodeHandle, type Rect, type Root, type Style } from "@zenbu-labs/pixel";
import { Fragment, useEffect, useMemo, useRef, useSyncExternalStore, type ReactNode } from "react";
import { hostname } from "node:os";
import { PROVIDER_IDS, SECTION, visibleSections } from "../core/categories";
import { kindLabel, plural, tilde } from "../core/format";
import { findUpgradeFor } from "../core/ordering";
import type { InstalledPackage, PackageDetails, PackageUpgrade, ProviderId, SectionId, SortMode, KindFilter } from "../core/types";
import { BAR_ROWS, HEADROOM_ROWS, ProgressBarCanvas, type ProgressBarModel } from "./bar";
import { MAX_ROWS, Store, extractSuggestedCommands, type RowItem, type StoreState } from "./store";

const BG: [number, number, number] = [0, 0, 0];
const FG = "#ececec";
const INACTIVE = "#bdbdbd";
const MUTED = "#909090";
const FAINT = "#555555";
const GREEN = "#4ade80";
const AMBER = "#fbbf24";
const RED = "#f87171";
const SLATE = "#7c8aa0";
const DOT_OFF = "#1c1c1c";
const GREEN_RGB: [number, number, number] = [74, 222, 128];
const AMBER_RGB: [number, number, number] = [251, 191, 36];
const CYAN_RGB: [number, number, number] = [34, 211, 238];

/** Width of n monospace characters. */
const ch = (fs: number, n: number): number => fs * 0.6 * n;

/** How this machine is named in the interface. */
const MACHINE = process.platform === "darwin" ? "este Mac" : "este equipo Linux";

const SECTION_LABEL: Record<SectionId, string> = {
    overview: "Resumen",
    apt: "apt",
    dnf: "dnf",
    pacman: "pacman",
    flatpak: "Flatpak",
    homebrew: "Homebrew",
    npm: "npm",
    pnpm: "pnpm",
    bun: "bun",
    cargo: "cargo",
    installers: "Instaladores",
};

const SECTION_BLURB: Record<SectionId, string> = {
    overview: `Actualizaciones pendientes en todos los gestores de ${MACHINE}.`,
    apt: "Paquetes del sistema Debian y Ubuntu gestionados con apt.",
    dnf: "Paquetes del sistema Fedora y RHEL gestionados con dnf.",
    pacman: "Paquetes del sistema Arch Linux gestionados con pacman.",
    flatpak: "Aplicaciones Flatpak instaladas desde flathub.",
    homebrew: "Fórmulas y casks administrados con brew.",
    npm: "Paquetes globales de Node.js con npm.",
    pnpm: "Paquetes globales con almacén compartido pnpm.",
    bun: "Paquetes globales en ~/.bun/install/global.",
    cargo: "Herramientas Rust instaladas con cargo install.",
    installers: "Instaladores oficiales por curl con lista blanca verificada.",
};

const SORT_LABEL: Record<SortMode, string> = { updatesFirst: "updates primero", name: "por nombre", version: "por versión" };
const KIND_LABEL: Record<KindFilter, string> = {
    all: "todos",
    formula: "fórmulas",
    cask: "casks",
    globalPackage: "global",
    tool: "tools",
    systemPackage: "sistema",
    flatpak: "flatpak",
};

const rgba = (c: [number, number, number], a: number): [number, number, number, number] => [
    c[0],
    c[1],
    c[2],
    Math.round(Math.max(0, Math.min(1, a)) * 255),
];

interface Ctx {
    state: StoreState;
    store: Store;
    fs: number;
    titleFs: number;
}

/** Monospace text primitive. */
function T({
    children,
    fs,
    color = FG,
    bold,
    style,
    onClick,
}: {
    children: ReactNode;
    fs: number;
    color?: Color;
    bold?: boolean;
    style?: Style;
    onClick?: () => void;
}) {
    return (
        <Text
            style={{
                fontFamily: "monospace",
                fontSize: fs,
                color,
                fontWeight: bold ? 700 : 400,
                selectable: false,
                wrap: false,
                flexShrink: 0,
                ...(onClick ? { pointerShape: "pointer", hoverColor: FG } : {}),
                ...style,
            }}
            onClick={onClick}
        >
            {children}
        </Text>
    );
}

/** Clickable terminal shortcut hint ("key label"). */
function Hint({
    k,
    label,
    fs,
    color = MUTED,
    keyColor = FG,
    onClick,
}: {
    k: string;
    label: string;
    fs: number;
    color?: Color;
    keyColor?: Color;
    onClick?: () => void;
}) {
    return (
        <Box style={{ flexShrink: 0, pointerShape: onClick ? "pointer" : "default" }} onClick={onClick}>
            <T fs={fs} color={keyColor} bold>
                {k}
            </T>
            <T fs={fs} color={color} style={onClick ? { hoverColor: FG } : undefined}>
                {" " + label}
            </T>
        </Box>
    );
}

function Sep({ fs }: { fs: number }) {
    return (
        <T fs={fs} color={FAINT} style={{ margin: { left: ch(fs, 2), right: ch(fs, 2) } }}>
            ·
        </T>
    );
}

// ---- inline dot-matrix micro-bar ---------------------------------------------

function hash(a: number, b: number): number {
    let h = Math.imul(a + 374761393, 668265263) ^ Math.imul(b + 1274126177, 2246822519);
    h = Math.imul(h ^ (h >>> 13), 3266489917);
    return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}

function Dots({
    fraction,
    color,
    count,
    fs,
    seed,
    dim = false,
}: {
    fraction: number;
    color: [number, number, number];
    count: number;
    fs: number;
    seed: number;
    dim?: boolean;
}) {
    const dot = Math.max(2, Math.round(fs * 0.24));
    const gap = Math.max(1, Math.round(fs * 0.13));
    const lit = fraction > 0 ? Math.max(1, Math.round(fraction * count)) : 0;
    return (
        <Box style={{ gap, flexShrink: 0, alignItems: "center" }}>
            {Array.from({ length: count }, (_, i) => {
                const on = i < lit;
                const k = hash(i + seed * 31, seed);
                const fill = !on ? DOT_OFF : k > 0.9 && !dim ? "#ffffff" : rgba(color, dim ? 0.35 : 0.55 + k * 0.45);
                return <Box key={i} style={{ width: dot, height: dot, cornerRadius: dot / 2, background: fill }} />;
            })}
        </Box>
    );
}

// ---- compact top dot-matrix progress bar ------------------------------------

function progressBarModel(state: StoreState): ProgressBarModel {
    if (state.running) {
        const { stepIndex, totalSteps, progress, color } = state.running;
        const stepFrac = progress?.fraction ?? null;
        const fraction =
            stepFrac !== null
                ? Math.max(0.02, Math.min(1, (stepIndex + stepFrac) / Math.max(1, totalSteps)))
                : totalSteps > 1 && stepIndex > 0
                  ? stepIndex / totalSteps
                  : null;
        return { mode: "running", fraction, color };
    }
    if (state.scan.phase === "scanning") {
        return { mode: "scanning", fraction: state.scanStep > 0 ? state.scanStep : null, color: CYAN_RGB };
    }
    if (state.lastError) {
        return { mode: "error", fraction: 1, color: [248, 113, 113] };
    }
    const pending = Object.keys(state.scan.upgrades).length;
    if (pending === 0) {
        return { mode: "idle", fraction: 1, color: GREEN_RGB };
    }
    // Show how much of the current update cycle is already completed vs pending.
    const total = state.completedCount + pending;
    const doneFrac = total > 0 ? state.completedCount / total : 0;
    const pendingFrac = total > 0 ? pending / total : 1;
    return {
        mode: "idle",
        fraction: doneFrac,
        color: GREEN_RGB,
        pendingFraction: pendingFrac,
        pendingColor: AMBER_RGB,
    };
}

function ProgressBarStrip({ root, store, state, fs }: Ctx & { root: Root }) {
    const ref = useRef<NodeHandle | null>(null);
    const rect: Rect | null = useRect(ref);
    const surface = useMemo(() => root.createSurface(), [root]);
    const canvas = useMemo(() => new ProgressBarCanvas(surface, BG), [surface]);
    const cell = Math.max(4, Math.round(fs * 0.42));
    const height = (BAR_ROWS + HEADROOM_ROWS) * cell;

    useEffect(() => {
        if (rect) canvas.resize(rect.width, rect.height, cell);
    }, [canvas, rect?.width, rect?.height, cell]);

    useEffect(() => {
        store.onBurst = (color, atFraction) => canvas.burst(color, atFraction);
        return () => {
            store.onBurst = null;
        };
    }, [store, canvas]);

    useEffect(() => {
        let last = Date.now();
        let idle = 0;
        const timer = setInterval(() => {
            const now = Date.now();
            if (idle > 0 && --idle > 0) return;
            canvas.setModel(progressBarModel(store.get()));
            const moving = canvas.step((now - last) / 1000);
            last = now;
            idle = moving ? 0 : 6;
        }, 16);
        return () => {
            clearInterval(timer);
            surface.close();
        };
    }, [canvas, store, surface]);

    return <Box ref={ref} surface={surface} style={{ width: "100%", height, flexShrink: 0 }} />;
}

/** Character fallback for terminals without kitty graphics. */
function CellProgressBar({ state, fs }: Ctx) {
    const model = progressBarModel(state);
    const filled = model.fraction ?? 0.35;
    const pending = model.pendingFraction ?? 0;
    const rest = Math.max(0, 1 - filled - pending);
    return (
        <Box style={{ width: "100%", height: Math.max(4, Math.round(fs * 0.55)), flexShrink: 0 }}>
            {filled > 0 ? <Box style={{ flexGrow: filled, flexBasis: 0, background: model.color }} /> : null}
            {pending > 0 ? <Box style={{ flexGrow: pending, flexBasis: 0, background: model.pendingColor ?? AMBER_RGB }} /> : null}
            {rest > 0 ? <Box style={{ flexGrow: rest, flexBasis: 0, background: "#141414" }} /> : null}
        </Box>
    );
}

function ProgressCaption({ state, store, fs }: Ctx) {
    const { running, scan } = state;
    if (running) {
        const p = running.progress;
        const stepTag = running.totalSteps > 1 ? `(${running.stepIndex + 1}/${running.totalSteps})` : "";
        return (
            <Box style={{ justifyContent: "space-between", alignItems: "center", gap: fs * 1.5, flexShrink: 0 }}>
                <Box style={{ gap: ch(fs, 1.5), flexShrink: 1, minWidth: 0, overflow: "hidden" }}>
                    <T fs={fs} color={GREEN} bold>
                        {running.title}
                    </T>
                    {stepTag ? <T fs={fs} color={MUTED}>{stepTag}</T> : null}
                    <T fs={fs} color={FG} style={{ flexShrink: 1, ellipsis: true }}>
                        {p ? p.label : running.currentDisplay}
                    </T>
                    {p?.transferred_text ? <T fs={fs} color={MUTED}>{p.transferred_text}</T> : null}
                    {p?.remaining_text ? <T fs={fs} color={FAINT}>{p.remaining_text}</T> : null}
                    {p?.percent_text ? (
                        <T fs={fs} color={GREEN} bold>
                            {p.percent_text}
                        </T>
                    ) : null}
                </Box>
                <Hint fs={fs} k="x" label="detener" keyColor={RED} color={MUTED} onClick={() => store.cancelRunning()} />
            </Box>
        );
    }
    if (scan.phase === "scanning") {
        return (
            <Box style={{ justifyContent: "space-between", flexShrink: 0 }}>
                <Box style={{ gap: ch(fs, 1.5) }}>
                    <T fs={fs} color={FG} bold>
                        Escaneando gestores
                    </T>
                    <T fs={fs} color={MUTED}>
                        {scan.current ?? "…"}
                    </T>
                </Box>
                <T fs={fs} color={FAINT}>
                    {`${Math.round(state.scanStep * 100)}%`}
                </T>
            </Box>
        );
    }
    const installed = PROVIDER_IDS.reduce((sum, id) => sum + (scan.packages[id]?.length ?? 0), 0);
    const updates = Object.keys(scan.upgrades).length;
    const managers = PROVIDER_IDS.filter((id) => scan.snapshots[id]?.status === "available").length;
    const tools = scan.installers.filter((i) => i.installed).length;
    return (
        <Box style={{ justifyContent: "space-between", alignItems: "center", flexShrink: 0 }}>
            <Box style={{ flexShrink: 0 }}>
                <T fs={fs} bold>
                    {installed}
                </T>
                <T fs={fs} color={MUTED}>
                    {" paquetes"}
                </T>
                <Sep fs={fs} />
                <T fs={fs} color={updates > 0 ? AMBER : GREEN} bold>
                    {updates > 0 ? `${updates} ${plural(updates, "actualización", "actualizaciones")}` : "Todo al día"}
                </T>
                <Sep fs={fs} />
                <T fs={fs}>{managers}</T>
                <T fs={fs} color={MUTED}>
                    {" gestores"}
                </T>
                <Sep fs={fs} />
                <T fs={fs}>{tools}</T>
                <T fs={fs} color={MUTED}>
                    {" curl"}
                </T>
            </Box>
            {state.completedCount > 0 ? (
                <T fs={fs} color={GREEN} bold>
                    {`${state.completedCount} ${plural(state.completedCount, "completada", "completadas")} en esta sesión`}
                </T>
            ) : null}
        </Box>
    );
}

// ---- top line ----------------------------------------------------------------

function TopLine({ state, store, fs, titleFs }: Ctx) {
    const mode = store.options.demo ? "demo" : store.options.dryRun ? "simulación" : null;
    const errorCount = (state.lastError ? 1 : 0) + state.logs.filter((l) => l.is_error).length;
    return (
        <Box style={{ justifyContent: "space-between", alignItems: "center", gap: fs * 2, flexShrink: 0 }}>
            <Box style={{ alignItems: "center", flexShrink: 0 }}>
                <T fs={titleFs} bold>
                    Curlbrew
                </T>
                <T fs={fs} color={FAINT} style={{ margin: { left: ch(fs, 2) } }}>
                    {hostname().replace(/\.local$/, "")}
                </T>
                {mode ? (
                    <T fs={fs} color={AMBER} bold style={{ margin: { left: ch(fs, 2) } }}>
                        {mode}
                    </T>
                ) : null}
            </Box>
            <Box style={{ gap: fs * 1.4, alignItems: "center", flexShrink: 0 }}>
                {errorCount > 0 ? (
                    <Hint fs={fs} k="e" label="copiar error" keyColor={RED} color={RED} onClick={() => store.copyError()} />
                ) : null}
                <Hint
                    fs={fs}
                    k="l"
                    label={state.logOpen ? "ocultar registro" : state.logs.length > 0 ? `registro (${state.logs.length})` : "registro"}
                    keyColor={state.logOpen ? GREEN : MUTED}
                    color={MUTED}
                    onClick={() => store.toggleLog()}
                />
                <Hint fs={fs} k="+/-" label="letra" keyColor={MUTED} color={FAINT} onClick={() => store.adjustZoom(0.08)} />
            </Box>
        </Box>
    );
}

// ---- copyable error banner (from Curlbrew desktop overview.rs) ---------------

function ErrorBox({ state, store, fs }: Ctx) {
    const activeManagerError = PROVIDER_IDS.includes(state.selected as ProviderId)
        ? state.scan.snapshots[state.selected as ProviderId]?.load_error ?? null
        : null;
    const banner =
        state.lastError ??
        (activeManagerError
            ? {
                  title: `Error en ${SECTION_LABEL[state.selected]}`,
                  message: activeManagerError,
                  suggestedCommands: extractSuggestedCommands(activeManagerError),
              }
            : null);
    if (!banner) return null;

    return (
        <Box
            style={{
                flexDirection: "column",
                gap: fs * 0.3,
                padding: { top: fs * 0.45, bottom: fs * 0.45, left: fs * 0.8, right: fs * 0.8 },
                background: [42, 14, 16, 220],
                cornerRadius: 4,
                flexShrink: 0,
            }}
        >
            <Box style={{ justifyContent: "space-between", alignItems: "center", gap: fs }}>
                <T fs={fs} color={RED} bold>
                    {`⚠ ${banner.title}`}
                </T>
                <Box style={{ gap: fs * 1.2, flexShrink: 0 }}>
                    <Hint fs={fs} k="e" label="copiar error" keyColor={RED} color={FG} onClick={() => store.copyError(banner.message)} />
                    {state.lastError ? (
                        <Hint fs={fs} k="esc" label="cerrar" keyColor={MUTED} color={FAINT} onClick={() => store.dismissError()} />
                    ) : null}
                </Box>
            </Box>
            <T fs={fs} color={RED} style={{ wrap: true, flexShrink: 1 }}>
                {banner.message}
            </T>
            {banner.suggestedCommands.length > 0 ? (
                <Box style={{ gap: fs * 1.4, flexShrink: 0 }}>
                    {banner.suggestedCommands.map((cmd, idx) => (
                        <Hint
                            key={idx}
                            fs={fs}
                            k="copiar"
                            label={`\`${cmd}\``}
                            keyColor={AMBER}
                            color={FG}
                            onClick={() => store.copyText(cmd, "Comando sugerido copiado.")}
                        />
                    ))}
                </Box>
            ) : null}
        </Box>
    );
}

// ---- left column: sections ---------------------------------------------------

function sectionValue(state: StoreState, id: SectionId): number {
    if (id === "overview") return Object.keys(state.scan.upgrades).length;
    if (id === "installers") return state.scan.installers.filter((i) => i.installed).length;
    return state.scan.packages[id as ProviderId]?.length ?? 0;
}

function sectionUpdates(state: StoreState, id: SectionId): number {
    if (id === "overview" || id === "installers") return 0;
    return Object.values(state.scan.upgrades).filter((u) => u.provider === id).length;
}

function SectionLine({ state, store, fs, id }: Ctx & { id: SectionId }) {
    const section = SECTION[id];
    const selected = state.selected === id;
    const focused = selected && state.pane === "sidebar";
    const value = sectionValue(state, id);
    const dimmed = state.hover !== null && state.hover !== id && !selected;
    const isOverview = id === "overview";
    const updates = sectionUpdates(state, id);
    const hasError = PROVIDER_IDS.includes(id as ProviderId) && Boolean(state.scan.snapshots[id as ProviderId]?.load_error);
    return (
        <Box
            style={{ alignItems: "center", gap: fs * 0.55, height: fs * 1.9, flexShrink: 0, pointerShape: "pointer" }}
            onClick={() => store.select(id, "list")}
            onMouseEnter={() => store.setHover(id)}
            onMouseLeave={() => store.setHover(null)}
        >
            <T fs={fs} color={selected ? section.color : FAINT} bold style={{ width: ch(fs, 1) }}>
                {focused ? "›" : selected ? "·" : ""}
            </T>
            <T fs={fs} color={hasError ? RED : section.color} style={{ width: ch(fs, 1) }}>
                {hasError ? "!" : "■"}
            </T>
            <T fs={fs} color={selected ? FG : dimmed ? FAINT : INACTIVE} bold={selected} style={{ width: ch(fs, 12) }}>
                {SECTION_LABEL[id]}
            </T>
            <T
                fs={fs}
                color={isOverview && value > 0 ? AMBER : selected ? FG : MUTED}
                bold={isOverview && value > 0}
                style={{ width: ch(fs, 4), justifyContent: "end" }}
            >
                {String(value)}
            </T>
            <T fs={fs} color={AMBER} bold style={{ width: ch(fs, 4), justifyContent: "end" }}>
                {!isOverview && updates > 0 ? `+${updates}` : ""}
            </T>
        </Box>
    );
}

function QuickActions({ state, store, fs }: Ctx) {
    if (state.scan.phase !== "done") return <T fs={fs} color={FAINT}>buscando actualizaciones…</T>;
    const total = Object.keys(state.scan.upgrades).length;
    if (total === 0) return <T fs={fs} color={GREEN}>todo al día</T>;
    const busy = state.running !== null;
    const armed = state.confirm !== null && state.confirm.key.startsWith("U:");
    return (
        <Box style={{ flexDirection: "column", gap: fs * 0.35 }}>
            <Box>
                <T fs={fs} color={AMBER} bold>
                    {total}
                </T>
                <T fs={fs} color={MUTED}>{` ${plural(total, "pendiente", "pendientes")}`}</T>
            </Box>
            {armed ? (
                <Hint
                    fs={fs}
                    k="Enter"
                    label="confirmar lote"
                    keyColor={RED}
                    color={RED}
                    onClick={() => store.confirmArmed()}
                />
            ) : (
                <Hint
                    fs={fs}
                    k="a"
                    label="actualizar todo"
                    keyColor={busy ? FAINT : AMBER}
                    color={busy ? FAINT : FG}
                    onClick={busy ? undefined : () => store.upgradeAll(true)}
                />
            )}
        </Box>
    );
}

function CliVersionFooter({ state, store, fs }: Ctx) {
    const { cliVersion, cliUpdate } = state;
    return (
        <Box
            style={{
                flexDirection: "column",
                gap: fs * 0.25,
                margin: { top: fs * 0.6 },
                padding: { top: fs * 0.55 },
            }}
        >
            <Box style={{ width: "100%", height: 1, background: "#262626", margin: { bottom: fs * 0.35 } }} />
            <T fs={fs} color={FAINT}>
                {`Curlbrew CLI · v${cliVersion}`}
            </T>
            {cliUpdate.status === "checking" ? (
                <T fs={fs} color={MUTED}>
                    comprobando versión…
                </T>
            ) : cliUpdate.status === "available" ? (
                <Box style={{ flexDirection: "column", gap: fs * 0.2 }}>
                    <T fs={fs} color={GREEN} bold>
                        {`v${cliUpdate.release.version} disponible`}
                    </T>
                    <Hint
                        fs={fs}
                        k="v"
                        label="ver release CLI"
                        keyColor={GREEN}
                        color={FG}
                        onClick={() => void store.checkCliVersion()}
                    />
                </Box>
            ) : cliUpdate.status === "up_to_date" ? (
                <Box style={{ flexDirection: "column", gap: fs * 0.15 }}>
                    <T fs={fs} color={GREEN}>
                        CLI al día
                    </T>
                    <Hint
                        fs={fs}
                        k="v"
                        label="comprobar CLI"
                        keyColor={MUTED}
                        color={FAINT}
                        onClick={() => void store.checkCliVersion()}
                    />
                </Box>
            ) : cliUpdate.status === "error" ? (
                <Box style={{ flexDirection: "column", gap: fs * 0.15 }}>
                    <T fs={fs} color={RED} style={{ ellipsis: true, flexShrink: 1 }}>
                        error al comprobar
                    </T>
                    <Hint
                        fs={fs}
                        k="v"
                        label="reintentar CLI"
                        keyColor={AMBER}
                        color={MUTED}
                        onClick={() => void store.checkCliVersion()}
                    />
                </Box>
            ) : (
                <Hint
                    fs={fs}
                    k="v"
                    label="comprobar versión CLI"
                    keyColor={SLATE}
                    color={MUTED}
                    onClick={() => void store.checkCliVersion()}
                />
            )}
        </Box>
    );
}

function Sidebar(ctx: Ctx) {
    const { state, fs } = ctx;
    const width = ch(fs, 27);
    return (
        <Box style={{ flexDirection: "column", width, flexShrink: 0, gap: fs * 0.2 }}>
            <T fs={fs} color={state.pane === "sidebar" ? MUTED : FAINT} style={{ margin: { bottom: fs * 0.35, left: ch(fs, 2) } }}>
                gestores
            </T>
            {visibleSections(state.scan).map((section) => (
                <SectionLine key={section.id} {...ctx} id={section.id} />
            ))}
            <Box style={{ flexGrow: 1 }} />
            <Box style={{ flexDirection: "column", padding: { left: ch(fs, 2) } }}>
                <QuickActions {...ctx} />
                <CliVersionFooter {...ctx} />
            </Box>
        </Box>
    );
}

// ---- right column ------------------------------------------------------------

function statusWord(state: StoreState, id: SectionId): { text: string; color: string } {
    if (id === "overview") {
        const updates = Object.keys(state.scan.upgrades).length;
        return { text: updates > 0 ? `${updates} ${plural(updates, "actualización", "actualizaciones")}` : "todo al día", color: updates > 0 ? AMBER : GREEN };
    }
    if (id === "installers") {
        const installed = state.scan.installers.filter((i) => i.installed).length;
        return { text: `${installed}/${state.scan.installers.length} instalados`, color: installed > 0 ? GREEN : FAINT };
    }
    const snapshot = state.scan.snapshots[id as ProviderId];
    if (!snapshot) return { text: "…", color: FAINT };
    if (snapshot.status === "available") return { text: snapshot.version ?? "disponible", color: GREEN };
    if (snapshot.status === "missing") return { text: "no instalado", color: FAINT };
    return { text: "error", color: RED };
}

function MainHeader(ctx: Ctx) {
    const { state, store, fs, titleFs } = ctx;
    const section = SECTION[state.selected];
    const status = statusWord(state, state.selected);
    const isManager = PROVIDER_IDS.includes(state.selected as ProviderId);
    const scanning = state.scan.phase === "scanning";
    const scopeUpdates = isManager
        ? Object.values(state.scan.upgrades).filter((u) => u.provider === state.selected).length
        : Object.keys(state.scan.upgrades).length;
    const showUpgradeAll = state.scan.phase === "done" && scopeUpdates > 0 && state.selected !== "installers";
    const armedBatch = state.confirm !== null && state.confirm.key.startsWith("U:");
    return (
        <Box style={{ flexDirection: "column", gap: fs * 0.3, flexShrink: 0 }}>
            <Box style={{ justifyContent: "space-between", alignItems: "center", gap: fs * 2 }}>
                <Box style={{ alignItems: "center", gap: ch(fs, 2), flexShrink: 1, minWidth: 0 }}>
                    <T fs={titleFs} color={section.color} bold>
                        {SECTION_LABEL[state.selected]}
                    </T>
                    <T fs={fs} color={status.color} bold>
                        {status.text}
                    </T>
                </Box>
                <Box style={{ flexShrink: 0, alignItems: "center", gap: fs * 1.4 }}>
                    {showUpgradeAll && !armedBatch ? (
                        <Hint
                            fs={fs}
                            k="a"
                            label={`actualizar todo (${scopeUpdates})`}
                            keyColor={state.running ? FAINT : GREEN}
                            color={state.running ? FAINT : GREEN}
                            onClick={state.running ? undefined : () => store.upgradeAll()}
                        />
                    ) : null}
                    {scanning ? (
                        <Hint fs={fs} k="x" label="detener escaneo" keyColor={RED} color={MUTED} onClick={() => store.cancelRunning()} />
                    ) : (
                        <Hint
                            fs={fs}
                            k="r"
                            label="buscar updates de dependencias"
                            keyColor={state.running ? FAINT : AMBER}
                            color={state.running ? FAINT : FG}
                            onClick={state.running ? undefined : () => store.rescan()}
                        />
                    )}
                </Box>
            </Box>
            <Box style={{ justifyContent: "space-between", alignItems: "center", gap: fs * 1.5 }}>
                <T fs={fs} color={FAINT} style={{ flexShrink: 1, ellipsis: true }}>
                    {SECTION_BLURB[state.selected]}
                </T>
                <Box style={{ gap: fs * 1.1, flexShrink: 0 }}>
                    <Hint fs={fs} k="␣" label="marcar" onClick={() => store.toggleSelect()} />
                    {state.selectedIds.length > 0 ? (
                        <Hint
                            fs={fs}
                            k="u"
                            label={`actualizar ${state.selectedIds.length} selec.`}
                            keyColor={GREEN}
                            onClick={() => store.upgrade()}
                        />
                    ) : null}
                    {state.selectedIds.length > 0 ? (
                        <Hint fs={fs} k="M" label="limpiar" onClick={() => store.clearSelection()} />
                    ) : null}
                    <Hint fs={fs} k="/" label="buscar" onClick={() => store.startFilter()} />
                    {isManager ? (
                        <Hint fs={fs} k="f" label="solo updates" keyColor={state.updatesOnly ? AMBER : FG} onClick={() => store.toggleUpdatesOnly()} />
                    ) : null}
                    {isManager ? <Hint fs={fs} k="s" label={SORT_LABEL[state.sort]} onClick={() => store.cycleSort()} /> : null}
                    {isManager ? <Hint fs={fs} k="t" label={KIND_LABEL[state.kindFilter]} onClick={() => store.cycleKindFilter()} /> : null}
                    {isManager ? <Hint fs={fs} k="i" label="instalar" keyColor={GREEN} onClick={() => store.openInstall()} /> : null}
                </Box>
            </Box>
        </Box>
    );
}

/** Full-width confirmation panel for batch actions, showing every planned command. */
function BatchConfirmBox({ state, store, fs }: Ctx) {
    const confirm = state.confirm;
    if (!confirm || !confirm.key.startsWith("U:")) return null;
    const cmds = confirm.plan.commands;
    return (
        <Box
            style={{
                flexDirection: "column",
                gap: fs * 0.25,
                margin: { top: fs * 0.25 },
                padding: { top: fs * 0.45, bottom: fs * 0.45, left: fs * 0.8, right: fs * 0.8 },
                background: [36, 18, 16, 230],
                cornerRadius: 4,
                flexShrink: 0,
            }}
        >
            <Box style={{ justifyContent: "space-between", alignItems: "center", gap: fs }}>
                <T fs={fs} color={RED} bold onClick={() => store.confirmArmed()}>
                    {`Confirmar: ${confirm.plan.title} (${cmds.length} ${plural(cmds.length, "comando", "comandos")})`}
                </T>
                <Box style={{ gap: fs * 1.3, flexShrink: 0 }}>
                    <Hint fs={fs} k="Enter / a" label="confirmar" keyColor={GREEN} color={FG} onClick={() => store.confirmArmed()} />
                    <Hint fs={fs} k="c" label="copiar" keyColor={AMBER} color={MUTED} onClick={() => void store.copyCommand()} />
                    <Hint fs={fs} k="esc" label="cancelar" keyColor={MUTED} color={FAINT} onClick={() => store.clearConfirm()} />
                </Box>
            </Box>
            {cmds.map((cmd, idx) => (
                <T key={idx} fs={fs} color={FG} style={{ wrap: true, flexShrink: 1 }}>
                    {`${idx + 1}. ${cmd.display}`}
                </T>
            ))}
            {confirm.plan.warning ? (
                <T fs={fs} color={AMBER} style={{ wrap: true, flexShrink: 1 }}>
                    {confirm.plan.warning}
                </T>
            ) : null}
        </Box>
    );
}

function FilterBar({ state, store, fs }: Ctx) {
    return (
        <Box style={{ alignItems: "center", gap: fs * 0.6, margin: { top: fs * 0.35 }, flexShrink: 0 }}>
            <T fs={fs} color={state.filterMode ? GREEN : FAINT} bold>
                /
            </T>
            <T fs={fs} color={state.filter.length > 0 || state.filterMode ? FG : FAINT} style={{ flexShrink: 1, ellipsis: true }}>
                {state.filter.length > 0 ? state.filter : "filtrar paquetes"}
            </T>
            {state.filterMode ? <T fs={fs} color={GREEN}>_</T> : null}
            <Hint fs={fs} k="esc" label={state.filterMode ? "cancelar" : "limpiar"} color={FAINT} keyColor={MUTED} onClick={() => store.cancelFilter()} />
        </Box>
    );
}

// ---- sudo password overlay ---------------------------------------------------

function PasswordView({ state, store, fs }: Ctx) {
    const modal = state.passwordModal;
    if (!modal) return null;
    const cmds = modal.plan.commands;
    const masked = "•".repeat(modal.value.length);
    return (
        <Box style={{ flexDirection: "column", flexGrow: 1, flexShrink: 1, minWidth: 0, gap: fs * 0.45, margin: { top: fs * 0.35 } }}>
            <Box
                style={{
                    flexDirection: "column",
                    gap: fs * 0.4,
                    padding: { top: fs * 0.7, bottom: fs * 0.7, left: fs * 0.9, right: fs * 0.9 },
                    background: [24, 20, 14, 245],
                    cornerRadius: 4,
                    flexShrink: 0,
                }}
            >
                <Box style={{ alignItems: "center", gap: ch(fs, 1.5) }}>
                    <T fs={fs} color={AMBER} bold>
                        sudo
                    </T>
                    <T fs={fs} color={FG} bold>
                        Autenticación de administrador
                    </T>
                </Box>
                <T fs={fs} color={INACTIVE} style={{ wrap: true, flexShrink: 1 }}>
                    {modal.title}
                </T>
                <Box style={{ flexDirection: "column", gap: fs * 0.15 }}>
                    {cmds.map((cmd, idx) => (
                        <T key={idx} fs={fs} color={MUTED} style={{ wrap: true, flexShrink: 1 }}>
                            {`${idx + 1}. ${cmd.display}`}
                        </T>
                    ))}
                </Box>
                <Box
                    style={{
                        alignItems: "center",
                        gap: ch(fs, 1),
                        margin: { top: fs * 0.25 },
                        padding: { top: fs * 0.4, bottom: fs * 0.4, left: fs * 0.7, right: fs * 0.7 },
                        background: [12, 12, 14, 255],
                        cornerRadius: 4,
                    }}
                >
                    <T fs={fs} color={AMBER} bold style={{ width: ch(fs, 12) }}>
                        Contraseña:
                    </T>
                    {modal.busy ? (
                        <T fs={fs} color={AMBER}>
                            verificando con sudo…
                        </T>
                    ) : (
                        <Fragment>
                            <T fs={fs} color={masked.length > 0 ? FG : FAINT} style={{ flexShrink: 1, ellipsis: true }}>
                                {masked.length > 0 ? masked : "escribe tu contraseña y pulsa Enter"}
                            </T>
                            <T fs={fs} color={GREEN}>
                                _
                            </T>
                        </Fragment>
                    )}
                </Box>
                {modal.error ? (
                    <T fs={fs} color={RED} style={{ wrap: true, flexShrink: 1 }}>
                        {modal.error}
                    </T>
                ) : null}
                <T fs={fs} color={FAINT} style={{ wrap: true, flexShrink: 1 }}>
                    Se envía a sudo por tubería privada; no se guarda ni aparece en los registros.
                </T>
                <Box style={{ gap: fs * 1.4, margin: { top: fs * 0.2 } }}>
                    <Hint fs={fs} k="enter" label="confirmar" keyColor={GREEN} color={FG} onClick={() => void store.submitPassword()} />
                    <Hint fs={fs} k="esc" label="cancelar" keyColor={MUTED} color={FAINT} onClick={() => store.cancelPassword()} />
                </Box>
            </Box>
        </Box>
    );
}

// ---- install overlay ---------------------------------------------------------

function InstallView(ctx: Ctx) {
    const { state, store, fs } = ctx;
    const modal = state.installModal;
    if (!modal) return null;
    const section = SECTION[modal.provider];
    const armed = state.confirm !== null && state.confirm.key.startsWith("enter:");
    const pick = modal.results[modal.row];
    return (
        <Box style={{ flexDirection: "column", flexGrow: 1, flexShrink: 1, minWidth: 0, gap: fs * 0.3 }}>
            <Box style={{ alignItems: "center", gap: ch(fs, 1), height: fs * 1.9, flexShrink: 0 }}>
                <T fs={fs} color={section.color} bold style={{ width: ch(fs, 10) }}>
                    instalar
                </T>
                <T fs={fs} color={modal.query.length > 0 || modal.busy ? FG : FAINT} style={{ flexShrink: 1, ellipsis: true }}>
                    {modal.query.length > 0 ? modal.query : "escribe un paquete y pulsa Enter"}
                </T>
                {!modal.searched ? <T fs={fs} color={GREEN}>_</T> : null}
            </Box>
            {modal.busy ? <T fs={fs} color={MUTED}>{`buscando en ${SECTION_LABEL[modal.provider]}…`}</T> : null}
            {modal.error ? (
                <Box style={{ gap: fs, alignItems: "center" }}>
                    <T fs={fs} color={RED} style={{ ellipsis: true, flexShrink: 1 }}>
                        {modal.error}
                    </T>
                    <Hint fs={fs} k="e" label="copiar error" keyColor={RED} color={FG} onClick={() => store.copyError(modal.error ?? undefined)} />
                </Box>
            ) : null}
            {modal.searched && !modal.busy && modal.results.length === 0 ? <T fs={fs} color={FAINT}>sin resultados</T> : null}
            {modal.results.length > 0 ? (
                <Box style={{ flexDirection: "column", flexGrow: 1, flexShrink: 1, overflow: "scroll", scrollbar: { width: 3, thumbColor: "#2a2a2a" } }}>
                    {modal.results.map((result, index) => {
                        const selected = index === modal.row;
                        return (
                            <Box
                                key={result.id}
                                style={{ alignItems: "center", gap: ch(fs, 1), height: fs * 1.85, flexShrink: 0, pointerShape: "pointer" }}
                                onClick={() => store.moveInstallRow(index - modal.row)}
                            >
                                <T fs={fs} color={selected ? section.color : FAINT} bold style={{ width: ch(fs, 1) }}>
                                    {selected ? "›" : ""}
                                </T>
                                <T fs={fs} color={selected ? FG : INACTIVE} bold={selected} style={{ width: ch(fs, 22), ellipsis: true, overflow: "hidden" }}>
                                    {result.name}
                                </T>
                                <T fs={fs} color={MUTED} style={{ width: ch(fs, 10) }}>
                                    {result.version ?? ""}
                                </T>
                                <T fs={fs} color={FAINT} style={{ flexShrink: 1, ellipsis: true }}>
                                    {result.summary ?? ""}
                                </T>
                            </Box>
                        );
                    })}
                </Box>
            ) : null}
            {armed && state.confirm && pick ? (
                <Box style={{ flexDirection: "column", gap: fs * 0.2, flexShrink: 0 }}>
                    <T fs={fs} color={RED} bold onClick={() => void store.installEnter()}>
                        {`Enter de nuevo para instalar ${pick.name}:`}
                    </T>
                    <T fs={fs} color={FG} style={{ ellipsis: true, flexShrink: 1 }}>
                        {state.confirm.plan.commands.map((c) => c.display).join(" && ")}
                    </T>
                </Box>
            ) : null}
            <Box style={{ gap: fs * 1.4, margin: { top: fs * 0.3 }, flexShrink: 0 }}>
                <Hint fs={fs} k="enter" label={modal.searched ? "instalar" : "buscar"} onClick={() => void store.installEnter()} />
                <Hint fs={fs} k="↑↓" label="elegir" onClick={() => store.moveInstallRow(1)} />
                <Hint fs={fs} k="esc" label="cerrar" color={FAINT} keyColor={MUTED} onClick={() => store.closeInstall()} />
            </Box>
        </Box>
    );
}

// ---- list rows & inline details ----------------------------------------------

function SelectionMarker({ id, state, fs }: { id: string; state: StoreState; fs: number }) {
    const checked = state.selectedIds.includes(id);
    if (!checked && state.selectedIds.length === 0) return null;
    return (
        <T fs={fs} color={checked ? GREEN : FAINT} bold={checked} style={{ width: ch(fs, 3) }}>
            {checked ? "[✓]" : "[ ]"}
        </T>
    );
}

function RowLine({ item, index, ctx }: { item: RowItem; index: number; ctx: Ctx }) {
    const { state, store, fs } = ctx;
    const section = SECTION[state.selected];
    const selected = state.row === index;
    const focused = selected && state.pane === "list";
    const marker = (
        <T fs={fs} color={focused ? section.color : FAINT} bold style={{ width: ch(fs, 1) }}>
            {focused ? "›" : selected ? "·" : ""}
        </T>
    );

    if (item.kind === "upgrade") {
        const { upgrade } = item;
        return (
            <Box
                style={{ alignItems: "center", gap: ch(fs, 1), height: fs * 1.85, flexShrink: 0, pointerShape: "pointer" }}
                onClick={() => store.setRow(index)}
            >
                {marker}
                <SelectionMarker id={upgrade.id} state={state} fs={fs} />
                <T fs={fs} color={SECTION[upgrade.provider].color} style={{ width: ch(fs, 1) }}>
                    ■
                </T>
                <T fs={fs} color={selected ? FG : INACTIVE} bold={selected} style={{ flexGrow: 1, flexShrink: 1, minWidth: 0, ellipsis: true, overflow: "hidden" }}>
                    {upgrade.name}
                </T>
                <T fs={fs} color={FAINT} style={{ width: ch(fs, 8) }}>
                    {SECTION[upgrade.provider].name.toLowerCase()}
                </T>
                <T fs={fs} color={AMBER} style={{ width: ch(fs, 10), justifyContent: "end" }}>
                    {upgrade.installed_version}
                </T>
                <T fs={fs} color={FAINT}>
                    →
                </T>
                <T fs={fs} color={GREEN} bold style={{ width: ch(fs, 10), justifyContent: "end" }}>
                    {upgrade.available_version}
                </T>
                {upgrade.pinned ? (
                    <T fs={fs} color={SLATE} style={{ width: ch(fs, 6) }}>
                        fijado
                    </T>
                ) : null}
            </Box>
        );
    }

    if (item.kind === "installer") {
        const { installer } = item;
        return (
            <Box
                style={{ alignItems: "center", gap: ch(fs, 1), height: fs * 1.85, flexShrink: 0, pointerShape: "pointer" }}
                onClick={() => store.setRow(index)}
            >
                {marker}
                <T fs={fs} color={installer.installed ? GREEN : FAINT} style={{ width: ch(fs, 1) }}>
                    {installer.installed ? "●" : "○"}
                </T>
                <T fs={fs} color={selected ? FG : INACTIVE} bold={selected} style={{ width: ch(fs, 18), ellipsis: true, overflow: "hidden" }}>
                    {installer.name}
                </T>
                <T fs={fs} color={MUTED} style={{ flexGrow: 1, flexShrink: 1, minWidth: 0, ellipsis: true }}>
                    {installer.version ?? ""}
                </T>
                <T fs={fs} color={installer.installed ? GREEN : FAINT} style={{ width: ch(fs, 11), justifyContent: "end" }}>
                    {installer.installed ? "instalado" : "no instalado"}
                </T>
            </Box>
        );
    }

    const { pkg } = item;
    const upgrade = findUpgradeFor(pkg, state.scan.upgrades);
    return (
        <Box
            style={{ alignItems: "center", gap: ch(fs, 1), height: fs * 1.85, flexShrink: 0, pointerShape: "pointer" }}
            onClick={() => store.setRow(index)}
        >
            {marker}
            {upgrade ? <SelectionMarker id={upgrade.id} state={state} fs={fs} /> : null}
            <T fs={fs} color={MUTED} style={{ width: ch(fs, 7) }}>
                {kindLabel(pkg.kind)}
            </T>
            <T fs={fs} color={selected ? FG : INACTIVE} bold={selected} style={{ flexGrow: 1, flexShrink: 1, minWidth: 0, ellipsis: true, overflow: "hidden" }}>
                {pkg.name}
            </T>
            {upgrade ? (
                <Fragment>
                    <T fs={fs} color={AMBER} style={{ width: ch(fs, 10), justifyContent: "end" }}>
                        {upgrade.installed_version}
                    </T>
                    <T fs={fs} color={FAINT}>
                        →
                    </T>
                    <T fs={fs} color={GREEN} bold style={{ width: ch(fs, 10), justifyContent: "end" }}>
                        {upgrade.available_version}
                    </T>
                    {upgrade.pinned ? (
                        <T fs={fs} color={SLATE} style={{ width: ch(fs, 6) }}>
                            fijado
                        </T>
                    ) : null}
                </Fragment>
            ) : (
                <T fs={fs} color={selected ? FG : MUTED} style={{ width: ch(fs, 12), justifyContent: "end" }}>
                    {pkg.version ?? ""}
                </T>
            )}
        </Box>
    );
}

function detailOf(state: StoreState, id: string): PackageDetails | "pending" | { error: string } | undefined {
    return state.details[id];
}

function ArmedBox({ state, store, fs, id }: { state: StoreState; store: Store; fs: number; id: string }) {
    const confirm = state.confirm;
    if (!confirm) return null;
    const matches = confirm.key === `u:${id}` || confirm.key === `d:${id}` || confirm.key === `i:${id}`;
    if (!matches) return null;
    const keyChar = confirm.key.startsWith("d:") ? "⌫/d" : confirm.key.startsWith("i:") ? "i" : "u";
    const verb = confirm.key.startsWith("d:") ? "desinstalar" : confirm.key.startsWith("i:") ? "instalar" : "actualizar";
    const run = () => {
        if (confirm.key.startsWith("d:")) store.uninstall();
        else if (confirm.key.startsWith("u:")) store.upgrade();
        else {
            const item = store.entries()[state.row];
            if (item?.kind === "installer") store.installInstaller(item.installer);
        }
    };
    const fullCmd = confirm.plan.commands.map((c) => c.display).join(" && ");
    return (
        <Box
            style={{
                flexDirection: "column",
                gap: fs * 0.25,
                margin: { top: fs * 0.2, bottom: fs * 0.2, left: ch(fs, 3) },
                padding: { top: fs * 0.35, bottom: fs * 0.35, left: fs * 0.7, right: fs * 0.7 },
                background: [36, 16, 16, 220],
                cornerRadius: 4,
            }}
        >
            <Box style={{ justifyContent: "space-between", gap: fs }}>
                <T fs={fs} color={RED} bold onClick={run}>
                    {`Pulsa ${keyChar} de nuevo para ${verb}:`}
                </T>
                <Hint fs={fs} k="c" label="copiar comando" keyColor={AMBER} color={FG} onClick={() => void store.copyCommand()} />
            </Box>
            <T fs={fs} color={FG} style={{ wrap: true, flexShrink: 1 }}>
                {fullCmd}
            </T>
            {confirm.plan.warning ? (
                <T fs={fs} color={AMBER} style={{ wrap: true, flexShrink: 1 }}>
                    {confirm.plan.warning}
                </T>
            ) : null}
        </Box>
    );
}

function ItemDetails({ item, index, ctx }: { item: RowItem; index: number; ctx: Ctx }) {
    const { state, store, fs } = ctx;
    const indent: Style = { padding: { left: ch(fs, 3) } };
    const line: Style = { alignItems: "center", flexShrink: 0, overflow: "hidden" };

    if (item.kind === "installer") {
        const { installer } = item;
        return (
            <Box style={{ flexDirection: "column", flexShrink: 0, gap: fs * 0.15, margin: { bottom: fs * 0.45 } }}>
                <Box style={{ ...line, ...indent }}>
                    <T fs={fs} color={MUTED} style={{ wrap: true, flexShrink: 1 }}>
                        {installer.summary ?? ""}
                    </T>
                </Box>
                <Box style={{ ...line, ...indent }}>
                    <T fs={fs} color={FAINT} style={{ margin: { right: ch(fs, 1) } }}>
                        $
                    </T>
                    <T fs={fs} color={FG} style={{ flexShrink: 1, ellipsis: true }}>
                        {installer.command}
                    </T>
                </Box>
                <ArmedBox state={state} store={store} fs={fs} id={installer.id} />
                <Box style={{ ...line, ...indent, gap: ch(fs, 2.5) }}>
                    {!installer.installed ? (
                        <Hint fs={fs} k="i" label="instalar" keyColor={GREEN} onClick={() => store.installInstaller(installer)} />
                    ) : null}
                    {installer.installed && installer.uninstall_command ? (
                        <Hint fs={fs} k="⌫" label="desinstalar" keyColor={RED} onClick={() => store.uninstall(index)} />
                    ) : null}
                    <Hint fs={fs} k="c" label="copiar comando" onClick={() => void store.copyCommand()} />
                    {installer.docs_url ? <Hint fs={fs} k="o" label="docs" onClick={() => store.openLink(index)} /> : null}
                </Box>
            </Box>
        );
    }

    const pkg: InstalledPackage =
        item.kind === "package"
            ? item.pkg
            : {
                  id: item.upgrade.id,
                  name: item.upgrade.name,
                  version: item.upgrade.installed_version,
                  provider: item.upgrade.provider,
                  kind: item.upgrade.kind,
                  summary: "",
                  location: null,
              };
    const upgrade: PackageUpgrade | undefined = item.kind === "upgrade" ? item.upgrade : findUpgradeFor(pkg, state.scan.upgrades);
    const detail = detailOf(state, pkg.id);
    const detailError = detail && detail !== "pending" && "error" in detail ? detail.error : null;
    const loaded = detail && detail !== "pending" && !("error" in detail) ? detail : null;
    const summaryText = detail === "pending" ? "cargando detalles…" : loaded?.summary || pkg.summary || "";
    const meta: string[] = [];
    if (pkg.location) meta.push(tilde(pkg.location));
    if (loaded?.location && loaded.location !== pkg.location) meta.push(tilde(loaded.location));
    if (loaded?.dependencies && loaded.dependencies.length > 0) {
        meta.push(`${plural(loaded.dependencies.length, "dep")}: ${loaded.dependencies.slice(0, 4).join(", ")}`);
    }

    return (
        <Box style={{ flexDirection: "column", flexShrink: 0, gap: fs * 0.15, margin: { bottom: fs * 0.45 } }}>
            {detailError ? (
                <Box style={{ ...line, ...indent, gap: fs }}>
                    <T fs={fs} color={RED} style={{ wrap: true, flexShrink: 1 }}>
                        {detailError}
                    </T>
                    <Hint fs={fs} k="e" label="copiar error" keyColor={RED} color={FG} onClick={() => store.copyError(detailError)} />
                </Box>
            ) : summaryText ? (
                <Box style={{ ...line, ...indent }}>
                    {upgrade?.pinned ? (
                        <T fs={fs} color={SLATE} bold style={{ margin: { right: ch(fs, 1.5) } }}>
                            fijado
                        </T>
                    ) : null}
                    <T fs={fs} color={detail === "pending" ? FAINT : MUTED} style={{ wrap: true, flexShrink: 1 }}>
                        {summaryText}
                    </T>
                </Box>
            ) : null}
            {meta.length > 0 ? (
                <Box style={{ ...line, ...indent }}>
                    <T fs={fs} color={FAINT} style={{ flexShrink: 1, ellipsis: true }}>
                        {meta.join("  ·  ")}
                    </T>
                </Box>
            ) : null}
            <ArmedBox state={state} store={store} fs={fs} id={pkg.id} />
            <Box style={{ ...line, ...indent, gap: ch(fs, 2.5) }}>
                <Hint fs={fs} k="u" label="actualizar" keyColor={AMBER} onClick={() => store.upgrade(index)} />
                <Hint fs={fs} k="⌫" label="desinstalar" keyColor={RED} onClick={() => store.uninstall(index)} />
                <Hint fs={fs} k="c" label="copiar comando" onClick={() => void store.copyCommand()} />
                {loaded?.homepage ? <Hint fs={fs} k="o" label="web" onClick={() => store.openLink(index)} /> : null}
            </Box>
        </Box>
    );
}

// ---- list & live log panel ---------------------------------------------------

function ListHeader(ctx: Ctx) {
    const { state, fs } = ctx;
    const isManager = PROVIDER_IDS.includes(state.selected as ProviderId);
    return (
        <Box style={{ gap: fs * 0.6, margin: { top: fs * 0.45, bottom: fs * 0.15 }, flexShrink: 0 }}>
            <T fs={fs} color={state.pane === "list" ? MUTED : FAINT} style={{ flexGrow: 1, margin: { left: ch(fs, 2) } }}>
                {state.selected === "overview"
                    ? "paquete · gestor · instalada → disponible"
                    : isManager
                      ? "tipo · paquete · versión"
                      : "herramienta · versión · estado"}
            </T>
        </Box>
    );
}

function Empty({ state, fs }: Ctx) {
    let text: string;
    if (state.scan.phase === "scanning") text = "escaneando gestores…";
    else if (state.filter.length > 0) text = "nada coincide con el filtro · pulsa esc para limpiar";
    else if (state.updatesOnly) text = "sin actualizaciones pendientes aquí · pulsa f para ver todo";
    else if (state.selected === "overview") text = "Todo está al día. No hay actualizaciones pendientes.";
    else if (state.selected === "installers") text = "no hay instaladores configurados.";
    else text = "no hay paquetes instalados aquí.";
    return (
        <T fs={fs} color={state.selected === "overview" && state.scan.phase === "done" ? GREEN : FAINT} style={{ margin: { top: fs * 0.6, left: ch(fs, 3) }, wrap: true, flexShrink: 1 }}>
            {text}
        </T>
    );
}

/** Live execution & error log drawer modeled on Curlbrew desktop (`views/log.rs`). */
function LogPanel({ state, store, fs }: Ctx) {
    if (!state.running && !state.logOpen) return null;
    const logs = state.logs.slice(-7);
    const hasErrors = state.logs.some((l) => l.is_error);
    return (
        <Box
            style={{
                flexDirection: "column",
                gap: fs * 0.25,
                margin: { top: fs * 0.4 },
                padding: { top: fs * 0.4, bottom: fs * 0.4, left: fs * 0.7, right: fs * 0.7 },
                background: [16, 16, 18, 255],
                cornerRadius: 4,
                flexShrink: 0,
            }}
        >
            <Box style={{ justifyContent: "space-between", alignItems: "center", gap: fs }}>
                <Box style={{ gap: ch(fs, 1.5), alignItems: "center" }}>
                    <T fs={fs} color={FG} bold>
                        Registro
                    </T>
                    {state.running ? (
                        <T fs={fs} color={GREEN}>
                            {`${state.running.stepIndex + 1}/${state.running.totalSteps}`}
                        </T>
                    ) : null}
                    {state.running?.progress ? (
                        <Dots fraction={state.running.progress.fraction ?? 0.25} color={GREEN_RGB} count={14} fs={fs} seed={7} />
                    ) : null}
                </Box>
                <Box style={{ gap: fs * 1.2, flexShrink: 0 }}>
                    {hasErrors ? <Hint fs={fs} k="e" label="copiar error" keyColor={RED} color={RED} onClick={() => store.copyError()} /> : null}
                    {state.logs.length > 0 ? <Hint fs={fs} k="L" label="copiar log" keyColor={FG} color={MUTED} onClick={() => store.copyLog()} /> : null}
                    {state.logs.length > 0 ? <Hint fs={fs} k="C" label="limpiar" keyColor={MUTED} color={FAINT} onClick={() => store.clearLogs()} /> : null}
                    {state.running ? (
                        <Hint fs={fs} k="x" label="detener" keyColor={RED} color={MUTED} onClick={() => store.cancelRunning()} />
                    ) : (
                        <Hint fs={fs} k="l" label="ocultar" keyColor={MUTED} color={FAINT} onClick={() => store.toggleLog()} />
                    )}
                </Box>
            </Box>
            {logs.length === 0 ? (
                <T fs={fs} color={FAINT}>
                    Los comandos y descargas aparecen aquí antes y durante la ejecución.
                </T>
            ) : (
                logs.map((entry, i) => (
                    <Box key={i} style={{ alignItems: "center", height: fs * 1.4, flexShrink: 0, overflow: "hidden" }}>
                        <T fs={fs} color={entry.is_error ? RED : entry.is_progress ? GREEN : MUTED} style={{ flexShrink: 1, ellipsis: true }}>
                            {entry.text}
                        </T>
                    </Box>
                ))
            )}
        </Box>
    );
}

function MainPane(ctx: Ctx) {
    const { state, store, fs } = ctx;
    const { rows: entries, total, hidden } = store.entriesInfo();
    const rows = useRef<(NodeHandle | null)[]>([]);
    useEffect(() => {
        rows.current[state.row]?.scrollIntoView(false);
    }, [state.row, state.selected, state.installModal]);
    const selectedItem = entries[state.row];
    return (
        <Box style={{ flexDirection: "column", flexGrow: 1, flexShrink: 1, minWidth: 0, gap: fs * 0.2 }}>
            <MainHeader {...ctx} />
            <BatchConfirmBox {...ctx} />
            <ErrorBox {...ctx} />
            {state.filterMode || state.filter.length > 0 ? <FilterBar {...ctx} /> : null}
            {state.passwordModal ? (
                <PasswordView {...ctx} />
            ) : state.installModal ? (
                <InstallView {...ctx} />
            ) : (
                <Fragment>
                    <ListHeader {...ctx} />
                    {entries.length === 0 ? (
                        <Empty {...ctx} />
                    ) : (
                        <Box style={{ flexDirection: "column", flexGrow: 1, flexShrink: 1, overflow: "scroll", scrollbar: { width: 3, thumbColor: "#2a2a2a" } }}>
                            {entries.map((item, index) => (
                                <Box
                                    key={item.kind === "upgrade" ? item.upgrade.id : item.kind === "installer" ? item.installer.id : item.pkg.id}
                                    style={{ flexDirection: "column", flexShrink: 0 }}
                                >
                                    <Box
                                        ref={(node: NodeHandle | null) => {
                                            rows.current[index] = node;
                                        }}
                                    >
                                        <RowLine item={item} index={index} ctx={ctx} />
                                    </Box>
                                    {index === state.row && selectedItem ? <ItemDetails item={item} index={index} ctx={ctx} /> : null}
                                </Box>
                            ))}
                        </Box>
                    )}
                    {hidden > 0 ? (
                        <T
                            fs={fs}
                            color={AMBER}
                            style={{ flexShrink: 0, margin: { top: fs * 0.5, left: ch(fs, 3) }, ellipsis: true }}
                        >
                            {`Mostrando ${MAX_ROWS} de ${total} · usa / para filtrar`}
                        </T>
                    ) : null}
                </Fragment>
            )}
            <LogPanel {...ctx} />
        </Box>
    );
}

// ---- bottom line -------------------------------------------------------------

function BottomLine({ state, fs }: Ctx) {
    let keys: [string, string][];
    if (state.passwordModal) {
        keys = [["enter", "confirmar"], ["esc", "cancelar"]];
    } else if (state.filterMode) {
        keys = [["esc", "cancelar"], ["enter", "filtrar"]];
    } else if (state.installModal) {
        keys = [["enter", "buscar / instalar"], ["↑↓", "elegir"], ["esc", "cerrar"]];
    } else if (state.pane === "sidebar") {
        keys = [["↑↓", "gestor"], ["→", "lista"], ["a", "actualizar todo"], ["r", "updates deps"], ["v", "versión CLI"], ["l", "registro"], ["q", "salir"]];
    } else {
        keys = [["↑↓", "mover"], ["/", "buscar"], ["a", "actualizar todo"], ["u", "actualizar uno"], ["⌫", "quitar"], ["c", "copiar"], ["i", "instalar"], ["q", "salir"]];
    }
    return (
        <Box style={{ justifyContent: "space-between", gap: fs * 1.5, flexShrink: 0 }}>
            <Box style={{ gap: fs * 1.2, flexShrink: 0 }}>
                {keys.map(([k, label]) => (
                    <Hint key={k} fs={fs} k={k} label={label} color={FAINT} keyColor={MUTED} />
                ))}
            </Box>
            {state.note ? (
                <T fs={fs} color={GREEN} style={{ flexShrink: 1, ellipsis: true }}>
                    {state.note}
                </T>
            ) : null}
        </Box>
    );
}

// ---- root app ----------------------------------------------------------------

export function App({ root, store }: { root: Root; store: Store }) {
    const state = useSyncExternalStore(store.subscribe, store.get);
    const info = root.info;
    const cells = info.renderer === "cells";
    const fs = Math.max(12, Math.round(info.basePx * state.zoom));
    const titleFs = Math.round(fs * 1.16);
    const ctx: Ctx = { state, store, fs, titleFs };
    return (
        <Box
            style={{
                flexDirection: "column",
                width: "100%",
                height: "100%",
                background: BG,
                padding: { top: fs * 0.7, bottom: fs * 0.7, left: fs * 1.1, right: fs * 1.1 },
                gap: fs * 0.4,
            }}
        >
            <TopLine {...ctx} />
            <ProgressCaption {...ctx} />
            {cells ? <CellProgressBar {...ctx} /> : <ProgressBarStrip {...ctx} root={root} />}
            <Box style={{ flexGrow: 1, flexShrink: 1, gap: fs * 2.4, margin: { top: fs * 0.5 }, minWidth: 0 }}>
                <Sidebar {...ctx} />
                <MainPane {...ctx} />
            </Box>
            <BottomLine {...ctx} />
        </Box>
    );
}
