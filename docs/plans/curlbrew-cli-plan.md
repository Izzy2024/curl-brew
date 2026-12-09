# Curlbrew CLI — Reverse Engineering & Implementation Plan

> **Goal**: Build a terminal-first CLI/TUI for **Curlbrew** (`curlbrew`) that replicates the exact graphical terminal UI/UX, architecture, and craftsmanship of `fix-storage` while preserving 100% of Curlbrew's Rust security guarantees, providers, and safety invariants.

---

## 1. Reverse Engineering of `fix-storage`

Inspected at `/Users/admin/.local/bin/fix-storage` → `/Users/admin/.fix-storage/node_modules/fix-storage/`.

| Dimension | Finding |
| --- | --- |
| **UI Framework** | **`@zenbu-labs/pixel`** (`0.2.24`) + **React 18** (`^18.3.1`, `react-jsx` runtime, `react-reconciler`, `useSyncExternalStore`) |
| **Rendering Engine** | Real hardware-accelerated pixels rendered into terminals via the **Kitty Graphics Protocol** (Ghostty, kitty, WezTerm, iTerm2, Rex), backed by `@zenbu-labs/pixel-native-darwin-arm64` + patched headless Electron runtime. Automatically degrades to a character cell renderer (`root.info.renderer === "cells"`) on non-graphics terminals. |
| **Compiler / Packager** | Pure **TypeScript 5.5+** (`tsc -p tsconfig.json` → CommonJS `dist/`). No webpack/esbuild/vite. Node.js `>=20.11`. |
| **CLI Launcher (`bin/*.cjs`)** | Plain Node.js script (`#!/usr/bin/env node`). Parses flags (`--help`, `--demo`, `--dry-run`, `--plain`, `--json`). When `--plain`, `--json`, or `!process.stdout.isTTY`, runs `dist/plain.js` directly in Node (instant startup, scriptable). Otherwise spawns `@zenbu-labs/pixel/dist/bin.js <appDir> -- <args>` with `stdio: "inherit"`, launching `package.json`'s `main: "dist/main.js"`. |
| **Distribution** | Installed under `~/.<tool>` (with `node_modules`) and symlinked into `~/.local/bin/<tool>` (no `sudo`). Requires `"trustedDependencies": ["@zenbu-labs/pixel"]` and `"allowScripts": { "@zenbu-labs/pixel": true }` so Pixel's `postinstall.mjs` downloads the patched Electron runtime. |
| **State Management** | Zero third-party store libraries. Single `Store` class exposing `get` / `subscribe` consumed via React 18 `useSyncExternalStore`. |
| **Visual Language** | Strict borderless monochrome-dark terminal aesthetic: **one monospace face at one base size** (`fs = Math.round(info.basePx * 0.85)`), pure black background (`BG = [0, 0, 0]`), zero borders/panels/cards; hierarchy comes strictly from color, font weight, and `ch(fs, n) = fs * 0.6 * n` column geometry. |
| **Signature Visual (`BarCanvas`)** | Custom 60fps BGRA pixel buffer rendered onto `root.createSurface()`. `BAR_ROWS = 7` dot-matrix rows + `HEADROOM_ROWS = 3` empty rows above for upward-floating pixel particles. Each category is a proportional horizontal segment of twinkling colored + occasional white glowing dots over a faint translucent wash (`0.07` alpha), with smooth easing, hover focus/dimming, hot white scanning/clearing edge, particle shedding, and pixel-accurate mouse hit-testing (`onMouseMove`, `onClick`). |
| **Inline Micro-Visuals (`Dots`)** | Small circular dot-matrix rows built with `<Box style={{ width: dot, height: dot, cornerRadius: dot / 2, background: fill }} />` beside every sidebar category and list row. |
| **5-Band Spatial Layout** | 1) **TopLine** (brand + context + mode badge left; live status right) · 2) **Totals** (key metrics separated by `·`, plus green session action counter right) · 3) **Meter / CellMeter** (live dot-matrix bar) · 4) **Two-Column Split** (Left sidebar: categories + bottom `QuickWins` actions; Right pane: breadcrumb/header + filter bar + scrollable `ItemLine` list with inline expandable `ItemDetails` right below the selected row) · 5) **BottomLine** (clickable context-sensitive keyboard `Hint`s left; transient status `note` right). |
| **Safety UX** | Never executes destructive/mutating actions on a single keypress. First press arms an inline red confirmation (`press again`) with a 4-second timeout; second press executes. Full `--dry-run` and `--demo` modes. |

### Exact Design Tokens to Replicate

```ts
export const BG: [number, number, number] = [0, 0, 0];
export const FG = "#e6e6e6";
export const INACTIVE = "#b5b5b5";
export const MUTED = "#8c8c8c";
export const FAINT = "#4f4f4f";
export const DOT_OFF = "#1c1c1c";
export const SCROLLBAR_THUMB = "#2a2a2a";
export const GREEN = "#4ade80";   // up-to-date, safe, success, updated count
export const AMBER = "#fbbf24";   // updates available, dry-run/demo badge, warning
export const RED = "#f87171";     // confirm destructive/mutating action, error
export const SLATE = "#7c8aa0";   // pinned / system / missing info
```

Section/manager RGB colors (matching `fix-storage` palette saturation):
- `overview`: `[251, 191, 36]` (`#fbbf24` — Amber, pending updates)
- `homebrew`: `[249, 115, 22]` (`#f97316` — Orange, Homebrew)
- `npm`: `[239, 68, 68]` (`#ef4444` — Red, npm)
- `pnpm`: `[234, 179, 8]` (`#eab308` — Yellow, pnpm)
- `bun`: `[236, 72, 153]` (`#ec4899` — Pink, bun)
- `installers`: `[34, 211, 238]` (`#22d3ee` — Cyan, official curl installers)

---

## 2. Curlbrew CLI Architecture (Hybrid Rust Engine + Pixel/React TUI)

Rather than duplicating ~3,000 lines of security-hardened Rust provider/runner/parser logic in TypeScript, Curlbrew CLI uses a **two-layer hybrid architecture**:

```
┌──────────────────────────────────────────────────────────────────────┐
│  cli/  (TypeScript + React 18 + @zenbu-labs/pixel 0.2.24)            │
│  bin/curlbrew.cjs  ──▶  dist/plain.js (--plain | --json | non-TTY)   │
│                    ──▶  pixel dist/main.js (interactive TUI)         │
│       └── src/ui/{app.tsx, bar.ts, store.ts}  (fix-storage UX)       │
│       └── src/core/{engine.ts, demo.ts, types.ts, categories.ts, …}  │
└───────────────────────────────┬──────────────────────────────────────┘
                                │ NDJSON over stdin/stdout (local child process)
┌───────────────────────────────▼──────────────────────────────────────┐
│  crates/curlbrew-engine  (Rust, edition 2024, #![forbid(unsafe_code)])│
│  Reuses curlbrew-core + curlbrew-providers directly:                 │
│   • ProviderCatalog (Homebrew, npm, pnpm, bun)                       │
│   • CurlCatalog + AllowlistedShellRunner                             │
│   • ProcessCommandRunner (argv-only, no shell, 0700 sandbox, PTY)    │
│   • CancelToken, PackageName/SearchText, PackageOrdering, Progress   │
└──────────────────────────────────────────────────────────────────────┘
```

### Why this architecture wins
1. **Single source of truth for security**: `#![forbid(unsafe_code)]`, argv-only execution, `0700` isolated working directory, `AllowlistedShellRunner` byte-exact catalog check, `PackageName`/`SearchText` validation, and `ProgressParser` (Homebrew queues, curl bars/meters, pnpm, npm) are NEVER re-implemented in JS.
2. **Server-side re-planning on execute**: The TUI NEVER sends raw shell strings or arbitrary argv to execute. It asks `plan` to display the exact verbatim command to the user, and on confirmation sends the semantic action (`upgrade`, `uninstall`, `install`, `upgrade_all`, `curl_install`, `curl_uninstall`) plus `expected_commands` — the Rust engine re-plans via the provider/catalog, verifies the command matches verbatim, and only then runs it!
3. **100% `fix-storage` look & feel**: `@zenbu-labs/pixel` + React 18 + 60fps `BarCanvas` surface gives the exact dot-matrix visual quality, particles, hover states, and `cells` fallback.
4. **Instant `--demo`, `--dry-run`, `--plain`, `--json`**: `--demo` works completely standalone in TypeScript (no Rust binary or network required); `--plain` and `--json` run cleanly without starting Pixel/Electron.

---

## 3. Repository & Directory Structure

```
curl-brew/
├── Cargo.toml                           # Add "crates/curlbrew-engine" to workspace.members
├── Makefile                             # Add engine, cli-build, cli-test targets
├── Scripts/
│   └── install-cli.sh                   # Installs engine + cli into ~/.curlbrew-cli & ~/.local/bin/curlbrew
├── crates/
│   └── curlbrew-engine/                 # [Lane A — Agent 1]
│       ├── Cargo.toml
│       ├── src/
│       │   ├── main.rs                  # CLI flags (--version, --once-scan) & NDJSON stdio loop
│       │   ├── protocol.rs              # Request / Event serde DTOs (strict schema below)
│       │   └── server.rs                # Stateful EngineServer, worker threads, CancelToken, ProgressParser
│       └── tests/
│           └── engine_tests.rs          # Deterministic tests with ScriptedRunner
└── cli/                                 # [Lane B — Agent 2 & Lane C — Agent 3]
    ├── package.json                     # @zenbu-labs/pixel@0.2.24, react@^18.3.1, typescript@^5.5.0
    ├── tsconfig.json                    # CommonJS, jsx: react-jsx, outDir: dist, strict: true
    ├── bin/
    │   └── curlbrew.cjs                 # CLI launcher (flags, plain/json vs pixel)
    ├── src/
    │   ├── main.tsx                     # [Lane C] Pixel createRoot + keyboard routing
    │   ├── plain.ts                     # [Lane B] --plain / --json output
    │   ├── core/                        # [Lane B]
    │   │   ├── types.ts                 # Shared domain + NDJSON protocol types
    │   │   ├── categories.ts            # Sidebar sections, RGB colors, blurbs
    │   │   ├── format.ts                # Version arrows, counts, truncation, tilde
    │   │   ├── ordering.ts              # Client-side filter/sort matching PackageOrdering
    │   │   ├── engine.ts                # Spawns curlbrew-engine, NDJSON framing, event emitter
    │   │   └── demo.ts                  # Standalone realistic demo data + simulated streaming ops
    │   └── ui/                          # [Lane C]
    │       ├── bar.ts                   # 60fps BarCanvas pixel dot-matrix meter + particles
    │       ├── store.ts                 # Store (useSyncExternalStore) + actions + double-press confirm
    │       └── app.tsx                  # 5-band fix-storage-style React/Pixel UI
    └── test/
        └── core.test.js                 # [Lane B] node --test unit tests for ordering, format, demo, plain
```

---

## 4. Shared Contracts (AUTHORITATIVE — All 3 Lanes MUST Match Exactly)

### 4.1 NDJSON Protocol (`curlbrew-engine` stdin/stdout)

Every message is a single JSON object terminated by `\n`. `stderr` is reserved for diagnostic logs only.

#### Client → Engine (`Request` on stdin)

```jsonc
// 1. Ping / capabilities
{"id": 1, "op": "hello"}

// 2. Full scan: streams provider snapshots, packages, curl installers, then upgrades
{"id": 2, "op": "scan"}

// 3. Lazy package details
{"id": 3, "op": "details", "provider": "homebrew", "kind": "formula", "name": "ripgrep"}

// 4. Remote package search for installing
{"id": 4, "op": "search", "provider": "homebrew", "query": "fd"}

// 5. Plan an action WITHOUT executing (returns exact verbatim PlannedCommand[])
{"id": 5, "op": "plan", "action": {
  "kind": "upgrade", "provider": "homebrew", "pkg_kind": "formula", "name": "jq"
}}
// Supported action variants (tagged by "kind"):
//   {"kind": "upgrade", "provider": string, "pkg_kind": PackageKind, "name": string}
//   {"kind": "uninstall", "provider": string, "pkg_kind": PackageKind, "name": string}
//   {"kind": "install", "provider": string, "pkg_kind": PackageKind, "name": string}
//   {"kind": "upgrade_all", "provider": string | null}  // null = all providers with pending updates
//   {"kind": "curl_install", "installer_id": string}
//   {"kind": "curl_uninstall", "installer_id": string}

// 6. Execute a previously planned action (engine re-plans & verifies expected_commands match!)
{"id": 6, "op": "execute", "action": { ... }, "expected_commands": ["..."], "dry_run": false}

// 7. Cancel active scan or execution via CancelToken
{"id": 7, "op": "cancel"}
```

#### Engine → Client (`Event` on stdout)

Every event has `"event"` (tag) and optional `"id"` (matching the originating request id):

```jsonc
// Response to "hello"
{"id": 1, "event": "hello", "version": "1.0.3", "providers": ["homebrew", "npm", "pnpm", "bun"]}

// Streaming events during "scan"
{"id": 2, "event": "scan_progress", "stage": "providers" | "installers" | "upgrades", "current": "homebrew"}
{"id": 2, "event": "provider_snapshot", "snapshot": {
  "id": "homebrew", "name": "Homebrew",
  "status": "available" | "missing" | "failed",
  "version": "Homebrew 4.4.0", "binary": "/opt/homebrew/bin/brew",
  "expected_binary": null, "error": null,
  "package_count": 48, "load_error": null
}}
{"id": 2, "event": "packages", "provider": "homebrew", "items": [
  {"id": "homebrew\tformula\tjq", "name": "jq", "version": "1.7.1", "provider": "homebrew", "kind": "formula", "summary": "...", "location": null}
]}
{"id": 2, "event": "installers", "items": [
  {
    "id": "magpie", "name": "Magpie", "summary": "...", "command": "curl -fsSL ...",
    "docs_url": "https://usemagpie.ai", "uninstall_command": "curl -fsSL ... --uninstall",
    "installed": true, "path": "/Applications/magpie.app/...", "version": "0.9.1"
  }
]}
{"id": 2, "event": "upgrades", "items": [
  {"id": "homebrew\tformula\tjq", "name": "jq", "provider": "homebrew", "kind": "formula", "installed_version": "1.7.1", "available_version": "1.8.0", "pinned": false}
]}
{"id": 2, "event": "scan_done", "cancelled": false}

// Response to "details"
{"id": 3, "event": "details", "package_id": "homebrew\tformula\tjq", "details": {
  "summary": "...", "homepage": "https://...", "location": "/opt/homebrew/...", "dependencies": ["oniguruma"], "pinned": false
}}

// Response to "search"
{"id": 4, "event": "search_results", "provider": "homebrew", "query": "fd", "items": [
  {"id": "homebrew\tformula\tfd", "name": "fd", "version": "10.2.0", "summary": "...", "provider": "homebrew", "kind": "formula"}
]}

// Response to "plan"
{"id": 5, "event": "plan", "title": "Actualizar jq", "warning": null, "commands": [
  {"display": "/opt/homebrew/bin/brew upgrade --formula jq", "summary": "Actualizar jq", "argv": ["/opt/homebrew/bin/brew", "upgrade", "--formula", "jq"]}
]}

// Streaming events during "execute"
{"id": 6, "event": "op_started", "index": 0, "total": 1, "display": "/opt/homebrew/bin/brew upgrade --formula jq", "summary": "Actualizar jq"}
{"id": 6, "event": "op_stdout", "text": "..."}
{"id": 6, "event": "op_stderr", "text": "...", "is_error": false}
{"id": 6, "event": "op_progress", "progress": {
  "label": "Bottle jq (1.8.0)", "fraction": 0.62, "transferred_text": "1.2 MB / 2.0 MB",
  "remaining_text": "faltan 800 KB", "percent_text": "62%", "cli_bar_line": "[############········] 62% · ...", "is_finished": false
}}
{"id": 6, "event": "op_step_done", "index": 0, "exit_code": 0, "succeeded": true, "failure": null}
{"id": 6, "event": "op_finished", "succeeded": true, "cancelled": false, "summary": "1/1 completados"}

// Generic error for any request id
{"id": 5, "event": "error", "message": "el paquete no existe o el comando no coincide"}
```

`PackageKind` values match `curlbrew-core` serde `rename_all = "camelCase"`: `"formula" | "cask" | "globalPackage" | "tool"`.

### 4.2 Binary Discovery (`cli/src/core/engine.ts`)

`findEngineBinary()` checks in order:
1. `process.env.CURLBREW_ENGINE_BIN` (if set and executable)
2. Sibling packaged binary: `path.join(appDir, "bin", "curlbrew-engine")`
3. Workspace target dirs (for dev): `/tmp/curlbrew-cargo-target/release/curlbrew-engine`, `/tmp/curlbrew-cargo-target/debug/curlbrew-engine`, `path.resolve(appDir, "..", "target", "release", "curlbrew-engine")`, `path.resolve(appDir, "..", "target", "debug", "curlbrew-engine")`
4. `PATH` lookup for `curlbrew-engine`

### 4.3 CLI Flags (`bin/curlbrew.cjs`)

```
curlbrew [options]

  (no options)   Open the interactive pixel TUI (falls back to character view
                 in terminals without kitty graphics, or --plain when non-TTY).
  --dry-run      Interactive view; planned commands are shown and simulated, nothing executes.
  --demo         Interactive view on a made-up catalog; reads and modifies nothing.
  --plain        Print a plain text summary of managers, packages, and updates, then exit.
  --json         Print the inventory & updates summary as JSON, then exit.
  -v, --version  Show version.
  -h, --help     Show this help.
```

### 4.4 Interactive Keyboard & Mouse UX (`cli/src/ui/*` + `cli/src/main.tsx`)

| Context | Key | Action |
| --- | --- | --- |
| **Global** | `q` / `Ctrl+C` | Quit cleanly (cancels active ops & closes engine) |
| **Global** | `r` | Rescan all providers & upgrades |
| **Global** | `Tab` | Switch focus between Sidebar and List pane |
| **Global** | `l` | Toggle live operation log drawer |
| **Global** | `x` | Cancel running operation (`CancelToken`) |
| **Sidebar** | `↑` `↓` / `j` `k` | Select section (`Updates`, `Homebrew`, `npm`, `pnpm`, `bun`, `Installers`) |
| **Sidebar** | `→` / `l` / `Enter` | Focus right-hand list pane |
| **Sidebar** | `U` | Upgrade all pending updates (arms inline confirmation showing exact commands; press `U` again to execute) |
| **List** | `↑` `↓` / `j` `k` | Move highlighted row (inline `ItemDetails` expands automatically under selected row!) |
| **List** | `PgUp` / `PgDn` / `Home` / `End` | Fast scroll |
| **List** | `←` / `h` / `Esc` | Clear active filter/confirm or return to sidebar |
| **List** | `/` | Enter inline search/filter mode (`Esc` clears/exits, `Enter` confirms) |
| **List** | `f` | Toggle **updates only** filter |
| **List** | `s` | Cycle sort (`updates first` → `name` → `version`) |
| **List** | `t` | Cycle package kind filter (`all` → `formula` → `cask` → `global`) |
| **List** | `u` | Upgrade selected package (1st press fetches `plan` & displays exact verbatim command in RED/AMBER; 2nd press within 6s executes!) |
| **List** | `U` | Upgrade all outdated packages in current manager (or all managers in `Overview`) — double-press confirm with full command preview |
| **List** | `i` | Open inline remote install search for active manager (`Enter` searches, `↑↓` picks remote package, `Enter` plans & double-presses to install) |
| **List** | `⌫` / `d` | Uninstall selected package or curl installer (1st press plans & shows exact verbatim command; 2nd press executes) |
| **List** | `c` | Copy the planned/selected command to clipboard (`setClipboard`) |
| **List** | `o` | Open homepage / docs URL (`open` on macOS, or demo note) |
| **Mouse** | Click / Hover | Hover & click dot-matrix meter segments, sidebar items, list rows, filter/action hints, confirm prompts |

---

## 5. Parallel Delegation Plan (3 Rex Agents)

| Lane | Rex Block | Agent / Model | Ownership (Disjoint Files) | Brief & Done Marker |
| --- | --- | --- | --- | --- |
| **Lane A: Rust Engine** | `block:01a25b98-ae6e-737a-be48-5b8289291ac7` | `pi` (DeepSeek V4.1 Flash) | `crates/curlbrew-engine/**`, root `Cargo.toml`, `Makefile` | `docs/agents/cli-engine.md` → `docs/agents/cli-engine.done` |
| **Lane B: CLI Core & Packaging** | `block:01a25b9e-5cd8-7cf8-8cc5-5c02ec1b510f` | `pi-bolt` (DeepSeek V4.1 Flash) | `cli/package.json`, `cli/tsconfig.json`, `cli/bin/curlbrew.cjs`, `cli/src/core/**`, `cli/src/plain.ts`, `cli/test/**`, `Scripts/install-cli.sh` | `docs/agents/cli-core.md` → `docs/agents/cli-core.done` |
| **Lane C: Pixel/React TUI** | `block:01a25b9e-685f-7c02-884a-692e7a7aa773` | `omp` (GLM-5.3) | `cli/src/main.tsx`, `cli/src/ui/{bar.ts,store.ts,app.tsx}` | `docs/agents/cli-ui.md` → `docs/agents/cli-ui.done` |

### Integration & Verification Gate (After all 3 `.done` files exist)
1. `CARGO_TARGET_DIR=/tmp/curlbrew-cargo-target cargo test --workspace`
2. `CARGO_TARGET_DIR=/tmp/curlbrew-cargo-target cargo clippy --workspace --all-targets -- -D warnings`
3. `cd cli && npm run typecheck && npm run build && npm test`
4. Smoke tests: `node cli/bin/curlbrew.cjs --help`, `node cli/bin/curlbrew.cjs --demo --plain`, `node cli/bin/curlbrew.cjs --demo --json`, `node cli/bin/curlbrew.cjs --plain`, and interactive TUI launch check!
