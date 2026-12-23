# Curlbrew

**English** · [Español](README.es.md)

A native macOS app and an **interactive terminal CLI for macOS and Linux** to browse and manage **Homebrew (and Linuxbrew), apt, dnf, pacman, flatpak, npm, pnpm, bun and cargo**, and to run official `curl` installers with the command in plain sight.

The idea comes from [BrewUI](https://github.com/Homebrew/brewui): a window for people who don't want to live in the terminal, **without hiding what is about to run**. Every action shows the exact command and asks for confirmation before running it.

The code is independent. BrewUI is AGPL and this project does not reuse its code.

Curlbrew 1.3.2 is written in **Rust** with the interface rendered on the GPU by [Rune](https://github.com/anomalyco/rune). The whole workspace compiles with `#![forbid(unsafe_code)]`, and the command runner, ordering, progress parsing and update validation are plain, testable Rust with no shell in sight.

Further reading: [DOCUMENTATION.md](DOCUMENTATION.md) · [CONTRIBUTING.md](CONTRIBUTING.md) · [CHANGELOG.md](CHANGELOG.md)

<p align="center">
  <img src="Resources/AppIcon.png" width="128" alt="Curlbrew icon">
</p>

## Requirements

**Desktop app (macOS only for now)**

- macOS 14 (Sonoma) or later
- **Apple Silicon** (M1–M5). The binary is arm64; there is no Intel slice.

**CLI (`curlbrew`) — macOS and Linux**

- **macOS**: 14 (Sonoma) or later, Apple Silicon or Intel.
- **Linux**: any 64-bit distribution with glibc on **`x64` or `arm64`** (Ubuntu/Debian, Fedora/RHEL, Arch, and anything else that ships apt, dnf, pacman or flatpak).
- Node.js 20.11+ (macOS: `brew install node`; Linux: your distribution's package or https://nodejs.org).
- A terminal with the Kitty graphics protocol for the pixel dot-matrix view: **Ghostty, kitty, WezTerm, Konsole and Warp** on Linux; **Ghostty, kitty, WezTerm, iTerm2 and Rex** on macOS. Any other terminal automatically falls back to a character view.

**Building from source** (both platforms)

- A Rust toolchain (`rustup`; this machine builds with rustc 1.100, edition 2024).
- The desktop bundle additionally needs macOS with the Xcode command-line tools for `codesign`.

`curlbrew` on **Ubuntu 24.04+** (or any system with `kernel.apparmor_restrict_unprivileged_userns=1`) may need Pixel's AppArmor profile enabled once; `Scripts/install-cli.sh` detects it and prints the exact command:
`sudo bash ~/.curlbrew-cli/node_modules/@zenbu-labs/pixel/scripts/apparmor.sh`.

## Terminal CLI (`curlbrew`)

Curlbrew ships a graphical terminal interface built with TypeScript, **React 19** and [`@zenbu-labs/pixel` 0.4.32](https://www.npmjs.com/package/@zenbu-labs/pixel), backed directly by the same `#![forbid(unsafe_code)]` Rust engine (`crates/curlbrew-engine`) over NDJSON so every security guarantee stays shared with the desktop app.

It runs on **macOS and Linux** (`x64` and `arm64`), shows only the managers the machine actually has, and elevates system package managers without ever blocking on a password prompt.

### Install the CLI

```bash
git clone https://github.com/Izzy2024/curl-brew.git
cd curl-brew
./Scripts/install-cli.sh
```

This builds `curlbrew-engine` (release) and `cli/`, installs into `~/.curlbrew-cli`, and links `~/.local/bin/curlbrew` without `sudo`. Remove it anytime with `./Scripts/install-cli.sh --uninstall`.

Useful flags and variables:

- `--skip-engine` installs only the CLI, `--skip-build` reuses an existing `cli/dist`.
- `CURLBREW_SKIP_PIXEL_DOWNLOAD=1` sets `PIXEL_SKIP_DOWNLOAD=1` during `npm ci` (no Electron runtime download), which is what CI and documentation builds use.
- On Linux the installer prints Node hints for `apt`/`dnf`/`pacman` and the AppArmor note described above.

### CLI usage

```bash
curlbrew              # interactive pixel TUI
curlbrew --demo       # made-up macOS catalog, reads and modifies nothing
curlbrew --demo-linux # made-up Linux catalog (apt, Flatpak, npm, cargo), touches nothing
curlbrew --dry-run    # real inventory, simulates execution without running commands
curlbrew --plain      # plain text summary of managers, updates and curl tools
curlbrew --json       # machine-readable JSON inventory and updates
curlbrew --export     # deterministic JSON manifest with inventory and safe reinstall commands
```

`--export` emits managers and packages in stable order, detected official installers, and shell-free reinstall commands (for example `brew install --formula -- jq`, `apt install -y -- htop`, `dnf install -y -- htop`, `pacman -S --noconfirm -- htop`, `flatpak install --user -y flathub org.mozilla.firefox`, `npm install --global -- <pkg>` or `cargo install --locked -- <tool>`). It omits unsafe names and any package whose summary is `Origen: …` (local or git Cargo installs), so something that did not come from the registry is never reinstalled by name.

### System managers on Linux

`apt`, `dnf` and `pacman` need root, so their commands are planned as `[sudo, "-n", …]` unless Curlbrew already runs as root (detected with `nix::unistd::Uid::effective()`, no `unsafe`). When `sudo` does not have an active cached ticket, the interactive CLI opens an **in-app masked password modal** (`••••••••`) before starting any step, validates the password via a private `stdin` pipe (`sudo -S -p "" -v` — never in `argv`, environment variables, disk or logs, and zeroed on drop), and reuses the cached `sudo` session for subsequent operations (falling back automatically to per-step `sudo -S -p "" --` if `sudoers` sets `timestamp_timeout=0`). Wrong passwords stay in the modal for an immediate retry. `flatpak` never uses `sudo`: user installs go with `--user`, system installs open the polkit dialog.

Arch forbids partial upgrades, so `pacman` refuses to upgrade a single package; use **Update all**, which is always one `pacman -Syu --noconfirm`. apt, dnf, pacman and flatpak also collapse their whole batch into a single transaction.

### CLI shortcuts

| Key | Action |
| --- | --- |
| `↑↓` / `jk` | Navigate managers or package rows |
| `→` / `Enter` / `Tab` | Switch between sidebar and package list |
| `r` | Re-scan **dependency updates** across all managers (main header) |
| `v` | Check **Curlbrew CLI version** against GitHub Releases (sidebar footer) |
| `/` · `f` · `s` · `t` | Filter · updates only · cycle sort · cycle kind |
| `u` · `U` · `i` · `⌫` | Upgrade · upgrade all · remote install · uninstall (double-press with verbatim command preview) |
| `Space` · `m` · `M` | Mark/unmark packages for batch upgrade · clear selection; `u` with a selection uses the engine-verified `Action::UpgradeSelected` |
| `c` · `e` · `o` | Copy command · copy error (plus suggested commands) · open homepage/docs |
| `l` · `L` · `C` · `x` | Toggle live log · copy log · clear log · cancel running operation |
| `+` / `-` / `0` | Increase / decrease / reset font size |
| `q` / `Ctrl+C` | Quit |

## Install

Download the installer from [Releases](../../releases), open it and drag **Curlbrew** into **Applications**.

The signature is **ad-hoc**, not notarized: there is no Apple developer account. macOS will ask for confirmation the first time. Open with **right-click → Open**, or clear the quarantine flag:

```bash
xattr -dr com.apple.quarantine /Applications/Curlbrew.app
```

## App updates

A push to `main` does not update anyone who already installed Curlbrew. The installed copy only changes when a [release](https://github.com/Izzy2024/curl-brew/releases/latest) exists with a `vX.Y.Z` tag higher than its own, plus the `Curlbrew-X.Y.Z.zip` asset.

The validation is the same one the Swift versions used, so an installed 0.3.x updates to 1.0.0 without reinstalling by hand: releases are fetched from `releases/latest`, drafts and prereleases are ignored, the tag must be `v` plus exactly three numbers, and the asset must be the zip of **this repository's** release — its URL is checked character by character, with no userinfo, query or fragment.

### If you already have it in Applications

1. Open **Curlbrew** from `/Applications`, not from the download folder. If macOS opened it in quarantine, move it to Applications and open it from there.
2. On launch it checks the latest release. There is also **Check for Update** in the toolbar and in Overview.
3. If there is a newer version, the button becomes **Update to X.Y.Z**. The sheet shows the zip URL.
4. **Update** downloads that zip, verifies its SHA-256 digest when the release publishes one, checks it contains `Curlbrew.app` with identifier `app.curlbrew.macos`, executable `Curlbrew` and that version, on arm64, replaces the running copy and reopens it.

The log at the bottom records the steps: the SHA-256 check, the bounded zip extraction, and the `lipo`, `codesign` and `xattr` commands. If GitHub has no releases yet, the notice says no version has been published.

### How to publish it

The change must be in the commit you tag. Then:

```bash
git tag v1.0.0
git push origin v1.0.0
```

The tag must be `v` plus three numbers (`v1.0.0`). `v1.0` or `v1.0.0-beta` neither trigger the workflow nor get offered by the app. The number must be higher than the installed copies: `0.10.0` is higher than `0.9.0`.

That runs `.github/workflows/release.yml` on an arm64 Mac. The workflow runs the test suite, builds with `CURLBREW_VERSION` set to the tag, signs the app and publishes the release, including the `Curlbrew-1.0.0.zip` that the **Update** button downloads.

The bundle version comes from the tag. Locally, `make app` takes the version from the latest git tag (`v0.3.1` gives `0.3.1`). To try another number: `CURLBREW_VERSION=1.0.0 make app`.

The signature is still ad-hoc. Whoever receives the update trusts this repository's release, not an Apple notarization.

## Build from source

```bash
git clone https://github.com/Izzy2024/curl-brew.git
cd curl-brew

make test     # cargo test --workspace
make clippy   # cargo clippy --workspace --all-targets -- -D warnings
make engine   # release build of curlbrew-engine (NDJSON backend for the CLI)
make app      # builds and signs Curlbrew.app
make snap     # regenerates the headless UI captures

cd cli && PIXEL_SKIP_DOWNLOAD=1 npm ci --no-audit --no-fund && npm run build && npm test

open Curlbrew.app   # macOS only
```

Builds always use a `CARGO_TARGET_DIR` under `/tmp` (the Makefile defaults to `/tmp/curlbrew-build`). The project folder may live on a volume that stamps Finder metadata onto build directories, and `codesign` rejects bundles that stay there; `/tmp` is a normal volume and it also keeps several parallel checkouts from fighting over one target directory.

The interface is rendered by Rune (`rune`, `rune-kit`, `rune-mac`): GPU-drawn views, no Xcode project, no SwiftUI. The same screens are tested headless — without opening a window — through Rune's `Runtime`, snapshot and accessibility APIs.

## Desktop app (Rune)

The window includes a **System / Light / Dark** theme selector in the toolbar (persisted in `~/.config/curlbrew/preferences.json`), **Open website** and **Reveal in Finder** buttons on package and installer detail cards, and a search box with an **All / Installed / Available** status filter in the **Installers** section. Each manager has its own icon, including the new `cargo` icon.

## What it manages

| Manager | Platform | Inventory | Search / install / remove / upgrade |
| --- | --- | --- | --- |
| Homebrew | macOS, Linux (Linuxbrew) | formulae and casks; **formulae only** on Linux, where casks do not exist | yes, via `brew` with arguments, no shell |
| apt | Debian, Ubuntu | `dpkg-query -W` limited to `apt-mark showmanual` (`PackageKind::SystemPackage`) | yes, `sudo -n apt install/remove/upgrade`, `apt-cache search/show` |
| dnf | Fedora, RHEL | `dnf repoquery --userinstalled` (`PackageKind::SystemPackage`) | yes, `sudo -n dnf install/remove/upgrade`, `dnf search`, `rpm -qi` |
| pacman | Arch | `pacman -Qe` explicit packages (`PackageKind::SystemPackage`) | yes, `sudo -n pacman -S/-R`; upgrades are always `pacman -Syu` |
| flatpak | Linux | `flatpak list --app` with the `user`/`system` installation (`PackageKind::Flatpak`) | yes, no `sudo`: `--user` for user installs, polkit otherwise |
| npm | macOS, Linux | global packages | yes |
| pnpm | macOS, Linux | global packages | yes. In conversation, "pmp" means pnpm |
| bun | macOS, Linux | `~/.bun/install/global/package.json` | yes, always with `--global` |
| cargo | macOS, Linux | tools installed with `cargo install --list` (`PackageKind::Tool`) | yes: `cargo install --locked -- <name>` and `cargo uninstall -- <name>`. Upgrades via the official `https://index.crates.io` sparse index, with dependency-confusion protection for local/git installs |

`curl` installers only run if the text matches the allowlist in `CurlCatalog`. That includes Magpie (`curl -fsSL https://usemagpie.ai/install.sh | sh`): the app lands in `/Applications/magpie.app` or `~/Applications/magpie.app`, and the command in `~/.local/bin/magpie`. Removing it uses the same script with `--uninstall` and leaves `~/.config/magpie` in place. The allowlist also includes **Starship** (`curl -sS https://starship.rs/install.sh | sh`), **mise** (`curl https://mise.run | sh`) and **Zed** (`curl -f https://zed.dev/install.sh | sh`), each with its probe paths and official documentation.

Cargo never sends local or git installs (`Origen: …`) to crates.io nor upgrades them by name; a stable install never proposes pre-releases, and only crate-alphabet names (`[A-Za-z0-9_-]`) are accepted.

A package name cannot be a flag (`--force`) and is passed as an argument, never inside a shell string.

`bun outdated --global` is not used: on macOS it walks parent directories and lists a project that is not the global one.

## Updates first

Each manager's list opens sorted **updates first**: anything with a new version sits on top, in its own section with a count, and the rest below under "Up to date". No digging through hundreds of packages.

- **Overview** lists every pending update, grouped by manager, with `installed → available` and a button per package. There is also "Update all" per manager. The sidebar and Overview badges show the total.
- Toolbar filters: **Updates only**, **Sort** (updates first, name, version) and **Kind** (formula, cask, global).
- Search looks at name and summary. Switching managers resets the filters so the list is never left empty.

The ordering lives in `crates/curlbrew-core/src/ordering.rs` and is tested without UI in `crates/curlbrew-core/tests/core_tests.rs`, including `proptest` properties. Version comparison is numeric per component: `1.10.0` is higher than `1.9.2`.

## Security

Nothing runs blindly:

- The whole workspace compiles with `#![forbid(unsafe_code)]`: no `unsafe`, in any crate.
- Commands are built as `argv`, with no `zsh -c`. `ProcessCommandRunner` refuses to launch a shell and never interprets a package name as one.
- Package-manager commands run inside a private user-owned `0700` directory, so a tool walking upward looking for `package.json` or `.npmrc` cannot reach your project.
- `curl` installers go through `AllowlistedShellRunner`, which only accepts the exact lines in `CurlCatalog` under `/bin/zsh`, `/bin/bash` or `/bin/sh` with `-lc` (`default_shell()` picks per OS); any other script, another interpreter or extra arguments are rejected before launch.
- Before running, a mandatory confirmation sheet shows the full command, with an option to copy it.
- Operations can be **stopped**; the bottom log shows live download progress bars (in both the log and UI) and includes **Copy** and **Clear** actions.
- The update feed validates the release payload, the zip name, its exact URL and the bundle identity; the SHA-256 digest, when present, is checked before replacing the app.
- The Rune interface is exercised by headless UI tests (snapshots, view trees, `accessibility_json()`), so the confirmation dialog itself is under test without a window.

## Layout

```
crates/
  curlbrew-core/        models, binary locator (macOS + Linux paths), argv runner (PTY), ordering, progress parsing, update feed
  curlbrew-providers/    apt, dnf, pacman, flatpak, Homebrew, npm, pnpm, bun, cargo and the allowlisted curl installer catalog
  curlbrew-engine/       NDJSON stdio engine exposing core + providers to the CLI
  curlbrew-app/          Rune desktop interface and AppModel
cli/                     TypeScript + React 19 + @zenbu-labs/pixel terminal CLI (macOS and Linux)
Tests/Fixtures/          real CLI output captured from each manager
Scripts/                 package-app.sh, package-dmg.sh, install-cli.sh
.github/workflows/       release.yml publishes a release on vX.Y.Z; ci.yml runs Rust, CLI and installer jobs on ubuntu-latest plus a macOS job
Resources/               app icon (`AppIcon.png`), embedded logo (`AppLogo.png`) and optional background (`AppBackground.png`)
docs/                    architecture plans, migration baseline, Rune pin
Sources/, Tests/         Swift sources kept as the 1:1 reference for the Rust port
```

| Module | Responsibility |
| --- | --- |
| `curlbrew-core` | `InstalledPackage`, `PackageUpgrade`, `PackageOrdering`, `VersionText`, `BinaryLocator`, `ProcessCommandRunner` (PTY + `CancelToken`), `ProgressParser`, `AppUpdateFeed`, `UpgradeBatch` |
| `curlbrew-providers` | one `PackageProvider` per manager (`AptProvider`, `DnfProvider`, `PacmanProvider`, `FlatpakProvider`, `HomebrewProvider`, npm/pnpm/bun/cargo); `ProviderCatalog::make_for_platform`; `CurlCatalog` with the multi-shell `AllowlistedShellRunner` |
| `curlbrew-engine` | NDJSON stdio server with server-side re-planning & `expected_commands` verification (including `Action::UpgradeSelected`), streaming progress and `CancelToken` support |
| `curlbrew-app` | `RootView` (sidebar), `Overview`, `ProviderBrowser`, `InstallerBrowser`, `LogView`, `ConfirmDialog`, `InstallDialog`, `AppUpdateDialog`, `AppModel` (state and operations) |
| `cli/` | `@zenbu-labs/pixel` 0.4.32 + React 19 TUI (dot-matrix progress bar, OS-aware sidebar, `Space`/`m`/`M` multi-selection, copyable errors with `sudo -v`, live log, `--demo`/`--demo-linux`/`--dry-run`/`--plain`/`--json`/`--export`, CLI self-update check) |

The Rust port was written 1:1 against the Swift sources that stay under `Sources/` as reference; `docs/migration/baseline.md` captures the line the port started from. The architecture, concurrency model and testing setup are documented in [DOCUMENTATION.md](DOCUMENTATION.md).

## Artwork & Branding

The app icon (`Resources/AppIcon.png`), in-app emblem (`Resources/AppLogo.png`), and toggleable halftone background (`Resources/AppBackground.png`, controlled from the toolbar **Fondo** button and persisted in `~/.config/curlbrew/preferences.json`) are custom Curlbrew assets.

## License

MIT. See [LICENSE](LICENSE).
