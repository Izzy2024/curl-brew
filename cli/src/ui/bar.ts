/** Pure white, used for the occasional glowing dot and the hot active edge. */
const WHITE: [number, number, number] = [255, 255, 255];
const GREEN_RGB: [number, number, number] = [74, 222, 128];
const AMBER_RGB: [number, number, number] = [251, 191, 36];
const RED_RGB: [number, number, number] = [248, 113, 113];
const CYAN_RGB: [number, number, number] = [34, 211, 238];

/** Compact dot-matrix height: slim progress strip instead of a tall disk meter. */
export const BAR_ROWS = 3;
/** Compact headroom above the bar for upward-floating particles. */
export const HEADROOM_ROWS = 2;

export type ProgressMode = "idle" | "scanning" | "running" | "error";

export interface ProgressBarModel {
    mode: ProgressMode;
    /** 0..1 completion fraction when known; null triggers a smooth indeterminate pulse. */
    fraction: number | null;
    /** Primary accent color for the filled region (e.g. manager color or emerald green). */
    color: [number, number, number];
    /** Secondary trailing slice (e.g. pending updates in amber when idle). */
    pendingFraction?: number;
    pendingColor?: [number, number, number];
}

/** Anything that can blit a BGRA frame, i.e. pixel's `Surface`. */
export interface BarPresenter {
    present(frame: { bgra: Buffer; width: number; height: number }): void;
}

interface Particle {
    x: number;
    y: number;
    vx: number;
    vy: number;
    life: number;
    span: number;
    color: [number, number, number];
}

function hash(a: number, b: number): number {
    let h = Math.imul(a + 374761393, 668265263) ^ Math.imul(b + 1274126177, 2246822519);
    h = Math.imul(h ^ (h >>> 13), 3266489917);
    return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}

/**
 * Compact 60fps dot-matrix progress bar for Curlbrew:
 * - During install/upgrade: shows live download & step progress (0..100%) with
 *   a glowing leading edge, or a smooth indeterminate sweep while connecting.
 * - During scan: smooth scanning sweep across stages.
 * - When idle: calm green "todo al día" ribbon, or green + amber pending updates bar.
 * - On step/operation completion: releases subtle celebratory particles upward.
 */
export class ProgressBarCanvas {
    private presenter: BarPresenter;
    private background: [number, number, number];
    private width = 0;
    private height = 0;
    private cell = 6;
    private buffer = Buffer.alloc(0);
    private shownFraction = 0;
    private shownPending = 0;
    private hotEdge = 0;
    private particles: Particle[] = [];
    private time = 0;
    private model: ProgressBarModel = {
        mode: "scanning",
        fraction: null,
        color: CYAN_RGB,
    };

    constructor(presenter: BarPresenter, background: [number, number, number]) {
        this.presenter = presenter;
        this.background = background;
    }

    resize(width: number, height: number, cell: number) {
        width = Math.max(1, Math.floor(width));
        height = Math.max(1, Math.floor(height));
        cell = Math.max(3, Math.floor(cell));
        if (width === this.width && height === this.height && cell === this.cell) return;
        this.width = width;
        this.height = height;
        this.cell = cell;
        this.buffer = Buffer.alloc(width * height * 4);
    }

    setModel(model: ProgressBarModel) {
        this.model = model;
    }

    private get top(): number {
        return this.height - BAR_ROWS * this.cell;
    }

    /** Celebratory particle burst along the active edge (or full bar on finish). */
    burst(color: [number, number, number] = GREEN_RGB, atFraction?: number) {
        if (this.width === 0) return;
        const frac = atFraction ?? Math.max(0.15, Math.min(1, this.shownFraction || 0.85));
        const x = frac * this.width;
        const span = Math.max(this.cell * 8, this.width * 0.22);
        this.shed(x, span, color);
    }

    step(dt: number): boolean {
        if (this.width === 0) return false;
        dt = Math.min(dt, 0.1);
        this.time += dt;

        const { mode, fraction, pendingFraction = 0 } = this.model;
        const active = mode === "running" || mode === "scanning";
        const indeterminate = active && fraction === null;
        let moving = active;

        const target = fraction === null ? 0 : Math.max(0, Math.min(1, fraction));
        const ease = Math.min(1, dt * 10);
        if (!indeterminate) {
            const next = this.shownFraction + (target - this.shownFraction) * ease;
            if (Math.abs(target - next) < 0.0005) this.shownFraction = target;
            else {
                this.shownFraction = next;
                moving = true;
            }
        }

        const pendingTarget = Math.max(0, Math.min(1 - this.shownFraction, pendingFraction));
        const nextPending = this.shownPending + (pendingTarget - this.shownPending) * ease;
        if (Math.abs(pendingTarget - nextPending) < 0.0005) this.shownPending = pendingTarget;
        else {
            this.shownPending = nextPending;
            moving = true;
        }

        const hotTarget = active ? 1 : 0;
        this.hotEdge += (hotTarget - this.hotEdge) * Math.min(1, dt * 7);
        if (Math.abs(hotTarget - this.hotEdge) > 0.01) moving = true;

        this.advance(dt);
        if (this.particles.length > 0) moving = true;

        this.draw(indeterminate);
        this.presenter.present({ bgra: this.buffer, width: this.width, height: this.height });
        return moving;
    }

    private shed(x: number, widthSpan: number, color: [number, number, number]) {
        const scale = this.cell / 7;
        const count = Math.min(36, Math.max(12, Math.ceil((widthSpan / this.cell) * BAR_ROWS * 0.8)));
        const barHeight = BAR_ROWS * this.cell;
        for (let i = 0; i < count; i++) {
            const span = 0.4 + Math.random() * 0.65;
            this.particles.push({
                x: Math.max(2, Math.min(this.width - 2, x - Math.random() * widthSpan)),
                y: this.top + Math.random() * barHeight,
                vx: (-25 + Math.random() * 55) * scale,
                vy: -(25 + Math.random() * 90) * scale,
                life: span,
                span,
                color: Math.random() < 0.35 ? WHITE : color,
            });
        }
        if (this.particles.length > 400) this.particles.splice(0, this.particles.length - 400);
    }

    private advance(dt: number) {
        const lift = 45 * (this.cell / 7);
        let kept = 0;
        for (const p of this.particles) {
            p.life -= dt;
            if (p.life <= 0) continue;
            p.vy -= lift * dt;
            p.vx *= 1 - Math.min(1, dt * 1.5);
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            this.particles[kept++] = p;
        }
        this.particles.length = kept;
    }

    private blend(x: number, y: number, color: [number, number, number], alpha: number) {
        if (alpha <= 0 || x < 0 || y < 0 || x >= this.width || y >= this.height) return;
        if (alpha > 1) alpha = 1;
        const i = (y * this.width + x) * 4;
        const b = this.buffer;
        b[i] += (color[2] - b[i]) * alpha;
        b[i + 1] += (color[1] - b[i + 1]) * alpha;
        b[i + 2] += (color[0] - b[i + 2]) * alpha;
    }

    private wash(x0: number, y0: number, x1: number, y1: number, color: [number, number, number], alpha: number) {
        const xa = Math.max(0, Math.floor(x0));
        const xb = Math.min(this.width, Math.ceil(x1));
        const ya = Math.max(0, Math.floor(y0));
        const yb = Math.min(this.height, Math.ceil(y1));
        if (xb <= xa || yb <= ya) return;
        for (let y = ya; y < yb; y++) {
            for (let x = xa; x < xb; x++) this.blend(x, y, color, alpha);
        }
    }

    private dot(cx: number, cy: number, radius: number, color: [number, number, number], alpha: number, glow: number) {
        const reach = glow > 0 ? radius * 2.8 : radius + 1;
        const xa = Math.floor(cx - reach);
        const xb = Math.ceil(cx + reach);
        const ya = Math.floor(cy - reach);
        const yb = Math.ceil(cy + reach);
        for (let y = ya; y <= yb; y++) {
            for (let x = xa; x <= xb; x++) {
                const d = Math.hypot(x + 0.5 - cx, y + 0.5 - cy);
                let a = Math.min(1, Math.max(0, radius + 0.5 - d)) * alpha;
                if (glow > 0) {
                    const g = d / (radius * 1.55);
                    a += glow * Math.exp(-g * g) * (1 - a);
                }
                if (a > 0.004) this.blend(x, y, color, a);
            }
        }
    }

    private draw(indeterminate: boolean) {
        const { width, height, cell, buffer, background } = this;
        const { mode, color, pendingColor = AMBER_RGB } = this.model;
        const top = this.top;

        for (let i = 0; i < buffer.length; i += 4) {
            buffer[i] = background[2];
            buffer[i + 1] = background[1];
            buffer[i + 2] = background[0];
            buffer[i + 3] = 255;
        }

        const primaryColor = mode === "error" ? RED_RGB : color;
        const filledX = indeterminate ? 0 : this.shownFraction * width;
        const pendingX = indeterminate ? 0 : Math.min(width, filledX + this.shownPending * width);

        // Subtle translucent washes behind filled & pending segments.
        if (!indeterminate) {
            if (filledX > 1) this.wash(0, top, filledX, height, primaryColor, 0.08);
            if (pendingX > filledX + 1) this.wash(filledX, top, pendingX, height, pendingColor, 0.08);
        }

        const columns = Math.floor(width / cell);
        const offset = (width - columns * cell) / 2;
        const radius = Math.max(1, cell * 0.25);

        // Indeterminate sweeping beam position in 0..1.
        const sweepCenter = ((this.time * 0.65) % 1.35) - 0.175;
        const sweepWidth = 0.2;

        for (let column = 0; column < columns; column++) {
            const cx = offset + column * cell + cell / 2;
            const norm = width > 0 ? cx / width : 0;

            for (let row = 0; row < BAR_ROWS; row++) {
                const cy = top + row * cell + cell / 2;
                const kind = hash(column, row);
                const phase = hash(row + 101, column + 17);
                const twinkle = 0.72 + 0.28 * Math.sin(this.time * (0.9 + phase * 2.4) + phase * 40);

                if (indeterminate) {
                    const dist = Math.abs(norm - sweepCenter);
                    const beam = Math.max(0, 1 - dist / sweepWidth);
                    if (beam > 0.02) {
                        const intense = beam * beam;
                        if (beam > 0.72 && kind > 0.45) {
                            this.dot(cx, cy, radius, WHITE, Math.min(1, 0.55 + intense * 0.45), 0.28 * intense);
                        } else {
                            this.dot(cx, cy, radius, primaryColor, Math.min(1, 0.2 + intense * 0.85) * twinkle, 0.12 * intense);
                        }
                    } else {
                        this.dot(cx, cy, radius * 0.8, WHITE, 0.06, 0);
                    }
                    continue;
                }

                if (cx <= filledX) {
                    const lead = this.hotEdge > 0 ? Math.max(0, 1 - (filledX - cx) / (cell * 3.5)) * this.hotEdge : 0;
                    if (lead > 0.05 && kind < 0.35 + lead * 0.65) {
                        this.dot(cx, cy, radius, WHITE, Math.min(1, 0.65 + lead * 0.35), 0.32 * lead);
                    } else if (kind < 0.5) {
                        this.dot(cx, cy, radius, primaryColor, 0.5 * twinkle, 0);
                    } else if (kind < 0.88) {
                        this.dot(cx, cy, radius, primaryColor, 0.95 * twinkle, 0);
                    } else {
                        this.dot(cx, cy, radius, WHITE, 0.9 * twinkle, 0.2 * twinkle);
                    }
                } else if (cx <= pendingX) {
                    if (kind < 0.55) {
                        this.dot(cx, cy, radius, pendingColor, 0.45 * twinkle, 0);
                    } else if (kind < 0.9) {
                        this.dot(cx, cy, radius, pendingColor, 0.88 * twinkle, 0);
                    } else {
                        this.dot(cx, cy, radius, WHITE, 0.78 * twinkle, 0.14 * twinkle);
                    }
                } else {
                    this.dot(cx, cy, radius * 0.8, WHITE, 0.055, 0);
                }
            }
        }

        const size = Math.max(1, Math.round(cell / 3.5));
        for (const p of this.particles) {
            const alpha = Math.min(1, (p.life / p.span) * 1.4);
            const px = Math.round(p.x);
            const py = Math.round(p.y);
            for (let dy = 0; dy < size; dy++) {
                for (let dx = 0; dx < size; dx++) this.blend(px + dx, py + dy, p.color, alpha);
            }
        }
    }
}
