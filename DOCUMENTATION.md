# Curlbrew — technical documentation

This is the engineering guide to the Curlbrew codebase: how the workspace is put together, how it runs commands, how it stays safe, and how everything is tested. For using the app, read [README.md](README.md). For sending changes, read [CONTRIBUTING.md](CONTRIBUTING.md).

Everything here is Rust, edition 2024, and every crate compiles with `#![forbid(unsafe_code)]`.

## Architecture

Four Rust crates plus the TypeScript/Pixel CLI frontend, with one direction of dependencies. Neither the desktop app nor the CLI touches a package-manager binary directly; both go through `curlbrew-providers` and `curlbrew-core`.

The desktop crate is macOS-only (Rune/Metal); `curlbrew-core`, `curlbrew-providers`, `curlbrew-engine` and `cli/` build and run on **Linux (`x64`/`arm64`) and macOS**. That split is what `.github/workflows/ci.yml` encodes: `rust-linux` and `cli-linux` on `ubuntu-latest`, plus a full `macos` job.

```mermaid
flowchart LR
    subgraph cli["cli/ (TypeScript + React 19 + @zenbu-labs/pixel 0.4.32)"]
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
        C["ProviderCatalog::make_for_platform"]
        P["Linux: AptProvider · DnfProvider · PacmanProvider · FlatpakProvider<br/>Both: HomebrewProvider · NpmProvider · PnpmProvider · BunProvider · CargoProvider"]
        K["CurlCatalog (Magpie, Starship, mise, Zed…) + AllowlistedShellRunner (zsh · bash · sh)"]
    end
    subgraph core["curlbrew-core"]
        R["ProcessCommandRunner: argv, PTY, CancelToken, detached pumps"]
        L["BinaryLocator (macOS + Linux paths)"]
        U["privileges::is_effective_root (nix, no unsafe)"]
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
    P --> U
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
| `curlbrew-core` | Domain: `InstalledPackage`, `PackageUpgrade`, `PackageRef`, `PackageName`/`SearchText` validation, `BinaryLocator` (Homebrew, Linuxbrew, `/usr/{local/,}{s,}bin` and pnpm's XDG store), `PlannedCommand`/`CommandRunning`/`CancelToken`, `ProcessCommandRunner` (PTY, detached pumps), `privileges::is_effective_root`, `ScriptedRunner` (deterministic test runner), `PackageOrdering` + `VersionText`, `ProgressParser` + `DownloadProgress`, `AppUpdateFeed`, `UpgradeBatch` |
| `curlbrew-providers` | One `PackageProvider` per manager. Linux: `AptProvider` (`dpkg-query -W`, `apt-mark showmanual`, `apt list --upgradable`, `apt-cache search/show`), `DnfProvider` (`dnf repoquery --userinstalled`, `dnf check-update` exit code 0/100, `rpm -qi`), `PacmanProvider` (`pacman -Qe`, `checkupdates`/`pacman -Qu`, `pacman -Qi`), `FlatpakProvider` (`flatpak list --app`, `remote-ls --updates`, `flatpak info`). Both platforms: `HomebrewProvider` (JSON v2 `brew` output, `with_casks(false)` on Linuxbrew), `NpmProvider`/`PnpmProvider` (registry + global lists), `BunProvider`, `CargoProvider` (`cargo install --list`, `PackageKind::Tool`, crates.io sparse index). Plus `ProviderCatalog::make_for_platform` and `CurlCatalog` with the multi-shell `AllowlistedShellRunner` (`Magpie`, `starship`, `mise`, `zed` and existing entries) |
| `curlbrew-engine` | NDJSON stdio server bridging `curlbrew-core` + `curlbrew-providers` to the terminal CLI: streaming scans, server-side re-planning + `expected_commands` verification for every action including `Action::UpgradeSelected`, live `ProgressParser` frames, `CancelToken` cancellation, and `--dry-run` simulation |
| `curlbrew-app` | Rune interface: `RootView` sidebar plus `Overview`, `ProviderBrowser`, `InstallerBrowser`, `LogView`, `ConfirmDialog`, `InstallDialog`, `AppUpdateDialog`, driven by `AppModel`; includes the `Sistema/Claro/Oscuro` theme selector, Open web / Reveal in Finder actions and installer search/status filters |
| `cli/` | TypeScript + React 19 + `@zenbu-labs/pixel` 0.4.32 terminal CLI for macOS and Linux (`bin/curlbrew.cjs`, `src/main.tsx`, `src/plain.ts`, `src/core/*`, `src/core/export.ts`, `src/ui/*`) with compact dot-matrix progress bar, OS-aware sidebar (`defaultProviderIds`/`activeProviderIds`/`visibleSections`), `Espacio`/`m`/`M` batch selection, copyable error boxes with the `sudo -v` hint, live log, and separated dependency (`r`) vs CLI version (`v`) checks |

`Sources/` and `Tests/CellarCoreTests|CellarProvidersTests` keep the Swift sources the Rust code was ported 1:1 from; `docs/migration/baseline.md` records the exact starting line (Swift LOC counts, 49-test suite, 0.3.2 bundle).

## Concurrency without tokio

There is no async runtime and no reactive framework. The model is deliberately boring:

- **Worker threads.** Blocking work (spawning a manager CLI, parsing its output, checking GitHub) runs on plain `std::thread`s off the UI thread. `ProcessCommandRunner` itself reads child stdout/stderr on two **detached** threads that feed one `std::sync::mpsc` channel, so `on_event` is always called from a single thread — the UI never races itself. They are detached rather than scoped because a cancellation must never block the engine: a `sudo` child that is setuid-root cannot be signalled from an unprivileged process, and its pipes only reach EOF when that foreign process decides to exit.
- **`CancelToken`.** An `Arc<AtomicBool>` shared between the interface and the runner. The runner's receive loop polls it between events; when it fires it kills the child and still reports `Finished`. A cancellation before launch never spawns anything. `kill()` returning `ErrorKind::PermissionDenied` (`EPERM` on a setuid-root `sudo`) is handled explicitly: the runner reports `Finished(-15)` — the SIGTERM convention — and stops supervising instead of waiting for pipes it cannot close.
- **Generation token.** Every inventory refresh carries a generation number; results that arrive for an older generation are dropped, so a slow `brew list` reply can never overwrite a newer one.
- **Exit codes.** Normal exits report their code; a child killed by signal reports `-signal` (e.g. `-15` for the SIGTERM of a cancellation).

The pty detail worth knowing: `Command::spawn` borrows the builder, so the runner drops it immediately after spawning. The builder owns the pty slave fd; until it is dropped the parent still holds the slave and the master read never sees EOF. This mirrors the explicit `close(ptySlaveFD)` the Swift version did right after `process.run()`.

## Linux providers

`ProviderCatalog::make_for_platform(is_macos, locator, runner)` decides the list; `make_all` calls it with `cfg!(target_os = "macos")`:

- **macOS** — `HomebrewProvider`, `NpmProvider`, `PnpmProvider`, `BunProvider`, `CargoProvider`, exactly the `v1.2.0` list.
- **Linux** — each native manager is added only when `locator.locate(..)` finds it, in this order: `apt`, `dnf`, `pacman`, `flatpak`, `brew`, then always `npm`, `pnpm`, `bun`, `cargo`. A distribution never shows a manager it does not ship.

| Provider | `PackageKind` | Reads (C locale) | Plans (`sudo -n` unless root) |
| --- | --- | --- | --- |
| `AptProvider` | `SystemPackage` | `apt-mark showmanual` (optional), `dpkg-query -W -f=${Package}\t${Version}\t${binary:Summary}\n`, `apt list --upgradable`, `apt-cache search/show` | `apt install -y -- <pkg>`, `apt install --only-upgrade -y -- <pkg>`, `apt upgrade -y`, `apt remove -y -- <pkg>` |
| `DnfProvider` | `SystemPackage` | `dnf repoquery --userinstalled --qf %{name}\t%{evr}\t%{summary}\n`, `dnf check-update -q` (0 = nothing, 100 = updates, anything else is a failure), `rpm -qa` for installed versions, `dnf search`, `rpm -qi` | `dnf install -y -- <pkg>`, `dnf upgrade -y [-- <pkg>]`, `dnf remove -y -- <pkg>` |
| `PacmanProvider` | `SystemPackage` | `pacman -Qe`, `checkupdates` or `pacman -Qu` (a non-zero exit with no output means up to date), `pacman -Ss`, `pacman -Qi` | `pacman -S --noconfirm -- <pkg>`, `pacman -R --noconfirm -- <pkg>`, `pacman -Syu --noconfirm` |
| `FlatpakProvider` | `Flatpak` | `flatpak list --app --columns=application,version,description,installation`, `flatpak remote-ls --updates --app`, `flatpak search --columns …`, `flatpak info` | `flatpak install --user -y flathub <id>`, `flatpak update [--user] -y [<id>]`, `flatpak uninstall [--user] -y <id>` |

Three rules hold across all four:

1. **Every read runs under `LC_ALL=C`/`LANG=C`** (`linux::c_locale_env`). `apt list`, `dnf check-update` and `pacman` translate their headers and messages, which would break the parsers and make a scan depend on the desktop language.
2. **Elevation never blocks and supports in-CLI password auth.** `linux::Elevation` returns `None` when `sudo` is missing (better no plan than a plan that cannot run) and otherwise builds `[sudo, "-n", <tool>, …]` with a PTY, or `[<tool>, …]` when `privileges::is_effective_root()` — `nix::unistd::Uid::effective().is_root()`, so no `unsafe` — reports root. Before spawning any elevated step, `EngineServer::prepare_sudo` checks `sudo -n -v`; if no ticket is cached, the CLI opens a masked `PasswordView` modal and re-submits `Request::ExecuteSudo` with a `SecretText` (redacted in `Debug`, zeroed on drop without `unsafe`). The engine validates via `sudo -S -p "" -v` over a private `stdin` pipe (never in `argv`, env or logs), verifies ticket caching with `sudo -n -v` so the child tool runs with `Stdio::null()`, and falls back to per-step `sudo -S -p "" --` only if `sudoers` disables caching (`timestamp_timeout=0`).
3. **Package names are still validated, not rewritten.** Distribution listings qualify names (`libc6:i386`, `bash.x86_64`). The raw token goes through `PackageName::is_valid`; `:` is deliberately **not** in the allowlist, so a multi-arch row is skipped instead of being coerced. Only the trailing `.<arch>` that `dnf` appends is stripped, and only after the last dot, so `python3.11` survives.

Additional invariants:

- **Duplicates collapse to the newest version.** `linux::collapse_rows` keeps the highest `VersionText::compare` per name, which is what a `dpkg` database with a half-upgraded library or a `dnf` box with two `kernel-core` builds needs.
- **One transaction per batch.** `apt`, `dnf`, `pacman` and `flatpak` override `plan_upgrade_commands`, so the whole selection becomes a single command; the engine counts pending *packages* separately from the commands it will run.
- **Arch refuses partial upgrades.** `PacmanProvider::plan_upgrade(Some(_))` returns `None` and the engine answers with an explanation pointing at "Actualizar todo" (`pacman -Syu`), because upgrading one package on Arch leaves the system in a state the mirrors do not support.
- **Linuxbrew has no casks.** `HomebrewProvider::with_casks(false)` skips `list --cask`/`search --cask` and refuses to plan cask operations.
- **Flatpak is not elevated.** User installs use `--user`, system installs rely on the polkit dialog the user is already watching.

## Security in depth

Each layer assumes the previous one can fail:

1. **Input validation.** `PackageName::is_valid` rejects anything that starts with `-`, `.` or `/`, contains `..`, `//`, spaces or non-ASCII-allowlist characters, and caps length at 200. `SearchText::normalize` drops control characters and caps queries at 80. A package name can never become a flag or a path.
2. **No shell.** `ProcessCommandRunner` builds `argv` and refuses to launch `zsh`, `bash`, `sh` or `dash`. The executable must contain `/`, exist, be a regular file with an execute bit. `PATH` is rebuilt by `BinaryLocator::merged_search_paths` before the child runs: empty and relative entries are dropped and the known tool directories are appended. This stops a relative entry from shadowing `brew`, but it does **not** make an absolute entry harmless — an attacker-controlled `PATH` entry in an absolute directory is kept and still sorts first. What actually protects the call is that an app launched from Finder inherits launchd's `PATH`, which a local process cannot rewrite; a binary run from a terminal inherits that terminal's `PATH`.
3. **Allowlisted shells.** The only code allowed to touch a shell is `AllowlistedShellRunner`. It accepts `/bin/zsh`, `/bin/bash` or `/bin/sh` with `-lc` and exactly one script that is byte-identical to a `CurlCatalog` line (the official `curl | sh` installers such as Magpie); `default_shell()` picks the interpreter per OS. Another interpreter, a `-c` without `l`, an extra argument, a multi-line script or any other text never reaches a shell — it is rejected before spawn.
4. **Safe elevation without leaking secrets.** `apt`, `dnf` and `pacman` are planned as `sudo -n` for a normal user; root is detected with `nix::unistd::Uid::effective()` (no `unsafe`, no `libc` call of our own) and skips `sudo` entirely. When `sudo` needs a password, the CLI sends it in `Request::ExecuteSudo { sudo_password }` (`SecretText`, redacted in `Debug`, zeroed on drop) and `ProcessCommandRunner::run_streaming_with_stdin` feeds it once over an anonymous `stdin` pipe that closes immediately for EOF — never in `argv`, environment variables, disk, or event logs. A cancelled child that this process is not allowed to signal (`EPERM`) reports `Finished(-15)` instead of hanging.
5. **Isolated working directory.** Manager commands run inside `CommandDefaults::isolated_directory()`, a private `0700` directory under `$TMPDIR`, so a tool walking upward for `package.json` or `.npmrc` finds nothing but its own sandbox. The path is checked with `symlink_metadata`, so a pre-existing symlink, a directory owned by another user or a non-directory is refused instead of reused; when that happens the command is not given a working directory at all rather than inheriting the app's.
6. **Mandatory confirmation.** Every planned command is shown verbatim in `ConfirmDialog` before running, with a copy option. The dialog is part of the headless test suite, so it cannot be skipped or routed around by a refactor.
7. **Safe progress capture.** The PTY (`nix::pty::openpty`) keeps Homebrew progress bars live without `unsafe`; if allocation fails the runner degrades to a plain pipe. Terminal escape sequences are stripped and spinner-only frames dropped before parsing.
8. **Update validation.** `AppUpdateFeed` accepts only: payloads ≤ 1 MB, valid JSON objects, non-draft/non-prerelease releases, tags of the form `v` + exactly three ASCII-numeric components, an asset named `Curlbrew-{version}.zip`, and a download URL that must be exactly `https://github.com/Izzy2024/curl-brew/releases/download/v{version}/Curlbrew-{version}.zip` — no userinfo, query or fragment. The release **must** publish an `sha256:` digest; a release without one, or with a malformed one, is refused rather than installed unverified. The bundle then has to carry identifier `app.curlbrew.macos`, executable `Curlbrew` and the advertised version. The zip is expanded by `unpack_zip` (the `zip` crate), which rejects more than 10.000 entries and a declared uncompressed size over 200 MB **before writing anything**, refuses entries whose path escapes the destination, refuses absolute or escaping symlink entries, and caps the bytes it writes during decompression — so an archive bomb is stopped at the limit instead of after filling the disk. `codesign --verify` runs afterwards, but the bundle is ad-hoc signed, so that check only proves internal consistency; the guarantee that the bytes are the published ones comes from the mandatory digest.
9. **No `unsafe`.** Workspace-wide `#![forbid(unsafe_code)]` — a lint error, not a convention.
10. **Server-side re-planning in `curlbrew-engine`.** The terminal CLI never submits arbitrary `argv` or shell strings for execution. It requests a `plan` for a semantic action, displays the exact verbatim command to the user for double-press confirmation, and on confirm sends the semantic action plus `expected_commands`. `curlbrew-engine` re-plans via the provider or `CurlCatalog`, verifies every `display()` matches verbatim, and rejects any mismatch before spawning. Multi-selection uses the same path through `Action::UpgradeSelected`.
11. **Cargo dependency-confusion guard.** `CargoProvider` never sends local/git installs (`Origen: …`) to crates.io nor upgrades them by name; only crate-alphabet names (`[A-Za-z0-9_-]`) reach registry URLs, stable installs ignore pre-release candidates, and sparse-index lookups use the official `https://index.crates.io` layout. Web URLs reject userinfo/backslash authorities (`@` or `\\`), and helper child processes are reaped.

## Testing

- **Updater limits are tested with real zips.** `crates/curlbrew-app/src/updater/install.rs` builds archives with the `zip` crate on disk and asserts that an oversized declared size is refused before anything is written, an entry that escapes the destination is refused, absolute symlinks are refused while relative ones are kept, too many entries are refused, `directory_size` ignores symlinks and refuses deep trees, and `copy_tree` recreates links instead of walking them.
- **Integration tests, no UI.** `crates/curlbrew-core/tests/core_tests.rs` holds 38 tests: 27 ported 1:1 from `CoreTests.swift` (name/search validation, locator, shell rejection, update feed, bundle check, ordering, version comparison, progress parsing for Homebrew/`curl`/pnpm frames) plus cancellation coverage (pre-launch cancel, cancel during `Started`, killing `/bin/sleep` with and without a PTY), an empty-argv case and the Linux additions (locator paths for Linuxbrew/`sbin`/pnpm, the new `PackageKind`/`ProviderId` wire names). `crates/curlbrew-providers/tests/providers.rs` holds 64 tests: the `v1.2.0` suite (`CargoProvider` parsing, sparse index URLs, pre-release rules, search/details, shell-free planning, `CurlCatalog`) plus the `v1.3.0` block — `apt`/`dnf`/`pacman`/`flatpak` inventories from real fixtures, `sudo -n` vs `is_root`, missing `sudo`, `dnf check-update` exit 0/100/other, `checkupdates` and `pacman -Qu` empty exits, Arch partial-upgrade refusal, `flatpak --user`/system, `with_casks(false)`, `LC_ALL=C`/`LANG=C` on every read, `/bin/bash -lc` acceptance with a tampered-script rejection, and `make_for_platform(true/false)`.
- **Real fixtures.** `Tests/Fixtures/` contains actual CLI output: `brew-list-formula.txt`, `brew-list-cask.stderr.txt`, `brew-outdated.json`, `npm-ls-global.json`, `pnpm-list-global.json`, `pnpm-outdated.json`, `cargo-install-list.txt`, and the Linux set `linux-dpkg-query.txt`, `linux-apt-upgradable.txt`, `linux-dnf-userinstalled.txt`, `linux-dnf-check-update.txt`, `linux-pacman-qe.txt`, `linux-pacman-checkupdates.txt`, `linux-flatpak-list.txt`. Providers parse the real world, not synthetic JSON.
- **`proptest` properties.** `PackageName::is_valid` never accepts dangerous shapes; `VersionText::compare` is reflexive, antisymmetric and numeric (`1.10.0 > 1.9.2`); `PlannedCommand::display` never leaves an argument with spaces, quotes or empty unquoted.
- **Deterministic runner.** `ScriptedRunner` replays canned `Script`s keyed by argv, so provider logic is testable without any CLI installed.
- **Headless UI.** The Rune screens are exercised without opening a window: a headless `Runtime` renders the views, `make snap` regenerates PNG captures, tree dumps assert view structure, and `accessibility_json()` asserts what assistive technology would read — including the confirmation dialog, theme cycling, installer filters and open-web/Finder previews. The workspace suite currently reports **239 passing tests** (plus 3 environment-gated ignored): 45 app unit tests, 63 headless UI tests, 6 `curlbrew-core` unit tests, 38 `core_tests`, 23 `engine_tests` and 64 `providers` tests.
- **Engine & CLI tests.** `crates/curlbrew-engine/tests/engine_tests.rs` holds 23 deterministic tests covering streaming scans, every plan variant including `Action::UpgradeSelected`, batch package counting versus command counting, the Arch partial-upgrade message, `expected_commands` mismatch refusal, invalid package names, `--dry-run`, progress streaming, `CancelToken`, and `AllowlistedShellRunner`. `cli/test/core.test.js` holds 44 `node:test` tests covering version comparison, package ordering, Cargo sections and demo commands, the macOS and Linux demo catalogs (`--demo-linux`), per-platform sections and sidebar, `sudo -v` suggestions, platform-aware `open`/`xdg-open`, demo backend streaming/cancellation, multi-selection, `--export` manifests for the new managers, launcher flags, `--plain`/`--json` output and strict GitHub CLI release parsing.

## Packaging (macOS arm64)

- `make app` builds the release binary and hands it to `Scripts/package-app.sh`, which assembles `Curlbrew.app` (`CFBundleIdentifier: app.curlbrew.macos`, `CFBundleExecutable: Curlbrew`), sets the version from the latest git tag or `CURLBREW_VERSION` — always the tag on CI — and signs ad-hoc. There is no Intel slice and no notarization (no Apple developer account; users clear quarantine once, see [README.md](README.md)).
- The bundle is built outside the checkout (`/tmp/curlbrew-build`): `Documents` is a file-provider volume on macOS and stamps Finder metadata that `codesign` rejects.
- `make dmg` (optional, needs `brew install create-dmg`) produces the disk image used by the Releases page.
- `./Scripts/install-cli.sh` builds `curlbrew-engine` (release) and `cli/`, stages both into `~/.curlbrew-cli`, and symlinks `~/.local/bin/curlbrew` without `sudo` (`--uninstall` removes it cleanly). It is macOS/Linux aware: Node hints per package manager, `CURLBREW_SKIP_PIXEL_DOWNLOAD=1` to skip the Electron runtime, and an AppArmor notice on Ubuntu 24.04+ (or `kernel.apparmor_restrict_unprivileged_userns=1`) that runs *after* `stage`, so the probe sees the `node_modules` that were just installed and also fires on `--skip-build` updates.
- `.github/workflows/release.yml` runs the test suite, then `make app` with `CURLBREW_VERSION` equal to the pushed `vX.Y.Z` tag, on an arm64 runner.
- `.github/workflows/ci.yml` runs on every push to `main` and on pull requests: `rust-linux` (`cargo test`/`clippy` for `core`, `providers` and `engine` on `ubuntu-latest`), `cli-linux` (Node 22, `PIXEL_SKIP_DOWNLOAD=1 npm ci`, `npm run build && npm test`, plus `bash -n Scripts/install-cli.sh` and `--help`), and `macos` (the full workspace suite through `make test`/`make clippy` and the CLI tests).

### The Rune pin

`rune`, `rune-kit` and `rune-mac` are pre-release and pinned to one exact commit of `anomalyco/rune` (rev `471a69c1…`, branch `dev`, captured 2026-12-02). Every Rune line in the workspace `Cargo.toml` — dependencies and the `[patch.crates-io]` entries (`wgpu-hal`, `naga`, `winit`, …) — must point at that same rev; mixing revisions does not resolve. To bump: read Rune's root `Cargo.toml` at the new rev, copy its `[patch.crates-io]` list, and change all revs in one commit. `docs/migration/rune-pin.md` keeps the detailed procedure.

## Pointers

- Daily-driver usage and install flow: [README.md](README.md) / [README.es.md](README.es.md)
- Release history, including the Swift→Rust rewrite: [CHANGELOG.md](CHANGELOG.md)
- How to contribute, add a manager or an allowlisted installer: [CONTRIBUTING.md](CONTRIBUTING.md)
- The Swift line the port started from: [docs/migration/baseline.md](docs/migration/baseline.md)
