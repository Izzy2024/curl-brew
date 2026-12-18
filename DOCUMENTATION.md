# Curlbrew — technical documentation

This is the engineering guide to the Curlbrew codebase: how the workspace is put together, how it runs commands, how it stays safe, and how everything is tested. For using the app, read [README.md](README.md). For sending changes, read [CONTRIBUTING.md](CONTRIBUTING.md).

Everything here is Rust, edition 2024, and every crate compiles with `#![forbid(unsafe_code)]`.

## Architecture

Four Rust crates plus the TypeScript/Pixel CLI frontend, with one direction of dependencies. Neither the desktop app nor the CLI touches a package-manager binary directly; both go through `curlbrew-providers` and `curlbrew-core`.

```mermaid
flowchart LR
    subgraph cli["cli/ (TypeScript + React 18 + @zenbu-labs/pixel)"]
        TUI["Pixel TUI · ProgressBarCanvas · plain/json · --export (core/export.ts)"]
    end
    subgraph engine["curlbrew-engine (NDJSON stdio)"]
        E["EngineServer: re-plan + expected_commands verify (Action::UpgradeSelected included)"]
    end
    subgraph app["curlbrew-app (Rune UI)"]
        V["Views: RootView, Overview, ProviderBrowser, InstallerBrowser, LogView, ConfirmDialog, InstallDialog, AppUpdateDialog"]
        M["AppModel: state + operations"]
    end
    subgraph providers["curlbrew-providers"]
        C["ProviderCatalog"]
        P["HomebrewProvider · NpmProvider · PnpmProvider · BunProvider · CargoProvider"]
        K["CurlCatalog (Magpie, Starship, mise, Zed…) + AllowlistedShellRunner"]
    end
    subgraph core["curlbrew-core"]
        R["ProcessCommandRunner: argv, PTY, CancelToken"]
        L["BinaryLocator"]
        O["PackageOrdering · VersionText"]
        G["ProgressParser"]
        F["AppUpdateFeed"]
    end
    TUI -- "NDJSON stdin/stdout" --> E
    E --> C
    E --> R
    E --> G
    V --> M
    M --> C
    C --> P
    C --> K
    M --> R
    P --> R
    K --> R
    R --> L
    R -- "OperationEvent stream" --> M
    M --> G
    M --> O
    M --> F
```

Data flow for one operation:

1. A view fires an action (`AppModel`). Nothing has run yet.
2. `AppModel` asks the provider for a `PlannedCommand` — a pure `argv` vector plus summary, environment overlay, working directory and a PTY flag. Planning does not spawn anything.
3. The user sees the full command in the mandatory `ConfirmDialog` and confirms.
4. `ProcessCommandRunner` spawns the child and streams `OperationEvent`s (`Started`, `Stdout`, `Stderr`, `Finished`, `Failed`) back to `AppModel`.
5. `ProgressParser` turns raw chunks (Homebrew download queues with ANSI repaint frames, `curl` bars and meter tables, pnpm/npm lines) into `DownloadProgress` frames for the log and the UI bar.
6. The operation finishes; `AppModel` refreshes inventory and the list re-sorts updates-first via `PackageOrdering`.

The same layers serve the update dialog: `AppUpdateFeed` validates the GitHub release, and the download/replace pipeline reuses the same strict checks (see [Security](#security-in-depth)).

Multi-selection in the CLI sends a single `Action::UpgradeSelected { items }` semantic request; the engine de-duplicates the list, verifies every item still has a pending upgrade, and returns one `PlannedCommand` per package for the same verbatim `expected_commands` confirmation. `cli/src/core/export.ts` and `curlbrew --export` build a deterministic JSON manifest from the scan without running anything.

## Workspace layout

| Crate | What lives there |
| --- | --- |
| `curlbrew-core` | Domain: `InstalledPackage`, `PackageUpgrade`, `PackageRef`, `PackageName`/`SearchText` validation, `BinaryLocator`, `PlannedCommand`/`CommandRunning`/`CancelToken`, `ProcessCommandRunner` (PTY), `ScriptedRunner` (deterministic test runner), `PackageOrdering` + `VersionText`, `ProgressParser` + `DownloadProgress`, `AppUpdateFeed`, `UpgradeBatch` |
| `curlbrew-providers` | One `PackageProvider` per manager: `HomebrewProvider` (JSON v2 `brew` output), `NpmProvider`/`PnpmProvider` (registry + global lists), `BunProvider` (`~/.bun/install/global/package.json`), `CargoProvider` (`cargo install --list`, `PackageKind::Tool`, crates.io search and official sparse index CDN), plus `ProviderCatalog` and `CurlCatalog` with `AllowlistedShellRunner` for the official `curl` installers (`Magpie`, `starship`, `mise`, `zed` and existing entries) |
| `curlbrew-engine` | NDJSON stdio server bridging `curlbrew-core` + `curlbrew-providers` to the terminal CLI: streaming scans, server-side re-planning + `expected_commands` verification for every action including `Action::UpgradeSelected`, live `ProgressParser` frames, `CancelToken` cancellation, and `--dry-run` simulation |
| `curlbrew-app` | Rune interface: `RootView` sidebar plus `Overview`, `ProviderBrowser`, `InstallerBrowser`, `LogView`, `ConfirmDialog`, `InstallDialog`, `AppUpdateDialog`, driven by `AppModel`; includes the `Sistema/Claro/Oscuro` theme selector, Open web / Reveal in Finder actions and installer search/status filters |
| `cli/` | TypeScript + React 18 + `@zenbu-labs/pixel` interactive terminal CLI (`bin/curlbrew.cjs`, `src/main.tsx`, `src/plain.ts`, `src/core/*`, `src/core/export.ts`, `src/ui/*`) with compact dot-matrix progress bar, `Espacio`/`m`/`M` batch selection, copyable error boxes, live log, and separated dependency (`r`) vs CLI version (`v`) checks |

`Sources/` and `Tests/CellarCoreTests|CellarProvidersTests` keep the Swift sources the Rust code was ported 1:1 from; `docs/migration/baseline.md` records the exact starting line (Swift LOC counts, 49-test suite, 0.3.2 bundle).

## Concurrency without tokio

There is no async runtime and no reactive framework. The model is deliberately boring:

- **Worker threads.** Blocking work (spawning a manager CLI, parsing its output, checking GitHub) runs on plain `std::thread`s off the UI thread. `ProcessCommandRunner` itself reads child stdout/stderr on two scoped threads that feed one `std::sync::mpsc` channel, so `on_event` is always called from a single thread — the UI never races itself.
- **`CancelToken`.** An `Arc<AtomicBool>` shared between the interface and the runner. The runner's receive loop polls it between events; when it fires it kills the child and still reports `Finished`. A cancellation before launch never spawns anything.
- **Generation token.** Every inventory refresh carries a generation number; results that arrive for an older generation are dropped, so a slow `brew list` reply can never overwrite a newer one.
- **Exit codes.** Normal exits report their code; a child killed by signal reports `-signal` (e.g. `-15` for the SIGTERM of a cancellation).

The pty detail worth knowing: `Command::spawn` borrows the builder, so the runner drops it immediately after spawning. The builder owns the pty slave fd; until it is dropped the parent still holds the slave and the master read never sees EOF. This mirrors the explicit `close(ptySlaveFD)` the Swift version did right after `process.run()`.

## Security in depth

Each layer assumes the previous one can fail:

1. **Input validation.** `PackageName::is_valid` rejects anything that starts with `-`, `.` or `/`, contains `..`, `//`, spaces or non-ASCII-allowlist characters, and caps length at 200. `SearchText::normalize` drops control characters and caps queries at 80. A package name can never become a flag or a path.
2. **No shell.** `ProcessCommandRunner` builds `argv` and refuses to launch `zsh`, `bash`, `sh` or `dash`. The executable must contain `/`, exist, be a regular file with an execute bit. `PATH` is rebuilt by `BinaryLocator::merged_search_paths` before the child runs: empty and relative entries are dropped and the known tool directories are appended. This stops a relative entry from shadowing `brew`, but it does **not** make an absolute entry harmless — an attacker-controlled `PATH` entry in an absolute directory is kept and still sorts first. What actually protects the call is that an app launched from Finder inherits launchd's `PATH`, which a local process cannot rewrite; a binary run from a terminal inherits that terminal's `PATH`.
3. **Allowlisted shells.** The only code allowed to touch a shell is `AllowlistedShellRunner`, and it accepts exactly the command lines listed in `CurlCatalog` (the official `curl | sh` installers such as Magpie). Any other text never reaches a shell — it is rejected before spawn.
4. **Isolated working directory.** Manager commands run inside `CommandDefaults::isolated_directory()`, a private `0700` directory under `$TMPDIR`, so a tool walking upward for `package.json` or `.npmrc` finds nothing but its own sandbox. The path is checked with `symlink_metadata`, so a pre-existing symlink, a directory owned by another user or a non-directory is refused instead of reused; when that happens the command is not given a working directory at all rather than inheriting the app's.
5. **Mandatory confirmation.** Every planned command is shown verbatim in `ConfirmDialog` before running, with a copy option. The dialog is part of the headless test suite, so it cannot be skipped or routed around by a refactor.
6. **Safe progress capture.** The PTY (`nix::pty::openpty`) keeps Homebrew progress bars live without `unsafe`; if allocation fails the runner degrades to a plain pipe. Terminal escape sequences are stripped and spinner-only frames dropped before parsing.
7. **Update validation.** `AppUpdateFeed` accepts only: payloads ≤ 1 MB, valid JSON objects, non-draft/non-prerelease releases, tags of the form `v` + exactly three ASCII-numeric components, an asset named `Curlbrew-{version}.zip`, and a download URL that must be exactly `https://github.com/Izzy2024/curl-brew/releases/download/v{version}/Curlbrew-{version}.zip` — no userinfo, query or fragment. The release **must** publish an `sha256:` digest; a release without one, or with a malformed one, is refused rather than installed unverified. The bundle then has to carry identifier `app.curlbrew.macos`, executable `Curlbrew` and the advertised version. The zip is expanded by `unpack_zip` (the `zip` crate), which rejects more than 10.000 entries and a declared uncompressed size over 200 MB **before writing anything**, refuses entries whose path escapes the destination, refuses absolute or escaping symlink entries, and caps the bytes it writes during decompression — so an archive bomb is stopped at the limit instead of after filling the disk. `codesign --verify` runs afterwards, but the bundle is ad-hoc signed, so that check only proves internal consistency; the guarantee that the bytes are the published ones comes from the mandatory digest.
8. **No `unsafe`.** Workspace-wide `#![forbid(unsafe_code)]` — a lint error, not a convention.
9. **Server-side re-planning in `curlbrew-engine`.** The terminal CLI never submits arbitrary `argv` or shell strings for execution. It requests a `plan` for a semantic action, displays the exact verbatim command to the user for double-press confirmation, and on confirm sends the semantic action plus `expected_commands`. `curlbrew-engine` re-plans via the provider or `CurlCatalog`, verifies every `display()` matches verbatim, and rejects any mismatch before spawning. Multi-selection uses the same path through `Action::UpgradeSelected`.
10. **Cargo dependency-confusion guard.** `CargoProvider` never sends local/git installs (`Origen: …`) to crates.io nor upgrades them by name; only crate-alphabet names (`[A-Za-z0-9_-]`) reach registry URLs, stable installs ignore pre-release candidates, and sparse-index lookups use the official `https://index.crates.io` layout. Web URLs reject userinfo/backslash authorities (`@` or `\\`), and helper child processes are reaped.

## Testing

- **Updater limits are tested with real zips.** `crates/curlbrew-app/src/updater/install.rs` builds archives with the `zip` crate on disk and asserts that an oversized declared size is refused before anything is written, an entry that escapes the destination is refused, absolute symlinks are refused while relative ones are kept, too many entries are refused, `directory_size` ignores symlinks and refuses deep trees, and `copy_tree` recreates links instead of walking them.
- **Integration tests, no UI.** `crates/curlbrew-core/tests/core_tests.rs` holds 35 tests: 27 ported 1:1 from `CoreTests.swift` (name/search validation, locator, shell rejection, update feed, bundle check, ordering, version comparison, progress parsing for Homebrew/`curl`/pnpm frames) plus cancellation coverage (pre-launch cancel, cancel during `Started`, killing `/bin/sleep` with and without a PTY) and an empty-argv case. `crates/curlbrew-providers/tests/providers.rs` holds 35 tests, including `CargoProvider` installation parsing, sparse index URLs, upgrades/pre-release rules, search/details and shell-free planning, plus the expanded `CurlCatalog` entries.
- **Real fixtures.** `Tests/Fixtures/` contains actual CLI output (`brew-list-formula.txt`, `brew-list-cask.stderr.txt`, `brew-outdated.json`, `npm-ls-global.json`, `pnpm-list-global.json`, `pnpm-outdated.json`, `cargo-install-list.txt`). Providers parse the real world, not synthetic JSON.
- **`proptest` properties.** `PackageName::is_valid` never accepts dangerous shapes; `VersionText::compare` is reflexive, antisymmetric and numeric (`1.10.0 > 1.9.2`); `PlannedCommand::display` never leaves an argument with spaces, quotes or empty unquoted.
- **Deterministic runner.** `ScriptedRunner` replays canned `Script`s keyed by argv, so provider logic is testable without any CLI installed.
- **Headless UI.** The Rune screens are exercised without opening a window: a headless `Runtime` renders the views, `make snap` regenerates PNG captures, tree dumps assert view structure, and `accessibility_json()` asserts what assistive technology would read — including the confirmation dialog, theme cycling, installer filters and open-web/Finder previews. The workspace suite currently reports 203 passing tests (plus 3 environment-gated ignored), including 63 headless UI tests and 45 app unit tests.
- **Engine & CLI tests.** `crates/curlbrew-engine/tests/engine_tests.rs` holds 19 deterministic tests covering streaming scans, every plan variant including `Action::UpgradeSelected`, `expected_commands` mismatch refusal, invalid package names, `--dry-run`, progress streaming, `CancelToken`, and `AllowlistedShellRunner`. `cli/test/core.test.js` holds 33 `node:test` tests covering version comparison, package ordering, Cargo sections and demo commands, demo backend streaming/cancellation, multi-selection, `--export` export manifests, launcher flags, `--plain`/`--json` output, and strict GitHub CLI release parsing.

## Packaging (macOS arm64)

- `make app` builds the release binary and hands it to `Scripts/package-app.sh`, which assembles `Curlbrew.app` (`CFBundleIdentifier: app.curlbrew.macos`, `CFBundleExecutable: Curlbrew`), sets the version from the latest git tag or `CURLBREW_VERSION` — always the tag on CI — and signs ad-hoc. There is no Intel slice and no notarization (no Apple developer account; users clear quarantine once, see [README.md](README.md)).
- The bundle is built outside the checkout (`/tmp/curlbrew-build`): `Documents` is a file-provider volume on macOS and stamps Finder metadata that `codesign` rejects.
- `make dmg` (optional, needs `brew install create-dmg`) produces the disk image used by the Releases page.
- `./Scripts/install-cli.sh` builds `curlbrew-engine` (release) and `cli/`, stages both into `~/.curlbrew-cli`, and symlinks `~/.local/bin/curlbrew` without `sudo` (`--uninstall` removes it cleanly).
- `.github/workflows/release.yml` runs the test suite, then `make app` with `CURLBREW_VERSION` equal to the pushed `vX.Y.Z` tag, on an arm64 runner.

### The Rune pin

`rune`, `rune-kit` and `rune-mac` are pre-release and pinned to one exact commit of `anomalyco/rune` (rev `471a69c1…`, branch `dev`, captured 2026-12-02). Every Rune line in the workspace `Cargo.toml` — dependencies and the `[patch.crates-io]` entries (`wgpu-hal`, `naga`, `winit`, …) — must point at that same rev; mixing revisions does not resolve. To bump: read Rune's root `Cargo.toml` at the new rev, copy its `[patch.crates-io]` list, and change all revs in one commit. `docs/migration/rune-pin.md` keeps the detailed procedure.

## Pointers

- Daily-driver usage and install flow: [README.md](README.md) / [README.es.md](README.es.md)
- Release history, including the Swift→Rust rewrite: [CHANGELOG.md](CHANGELOG.md)
- How to contribute, add a manager or an allowlisted installer: [CONTRIBUTING.md](CONTRIBUTING.md)
- The Swift line the port started from: [docs/migration/baseline.md](docs/migration/baseline.md)
