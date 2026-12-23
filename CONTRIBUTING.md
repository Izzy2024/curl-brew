# Contributing to Curlbrew

Thanks for wanting to help. This page is the practical path from clone to merged PR; the architecture behind it is in [DOCUMENTATION.md](DOCUMENTATION.md), and the release history in [CHANGELOG.md](CHANGELOG.md).

## Local requirements

- A Rust toolchain (`rustup`; the project builds with rustc 1.100, edition 2024). The tests spawn real `/bin` tools, so POSIX is assumed.
- **Linux (`x64`/`arm64`) or macOS.** `curlbrew-core`, `curlbrew-providers`, `curlbrew-engine` and `cli/` build and are tested on both; `cargo test -p curlbrew-core -p curlbrew-providers -p curlbrew-engine` runs on a plain Linux box (that is the `rust-linux` CI job).
- The **desktop app** (`curlbrew-app`, Rune) needs macOS on **Apple Silicon**; it is arm64-only and is not part of the Linux job.
- For the CLI (`cli/`): Node.js 20.11+ (`brew install node` on macOS, your distribution's package or https://nodejs.org on Linux).
- Optional: `create-dmg` (`brew install create-dmg`) if you want to build the disk image (macOS only).

## Conventions

These are enforced or verified, not aspirational:

- **No `unsafe`, ever.** Every crate compiles with `#![forbid(unsafe_code)]`. Keep it that way, including new crates.
- **Zero clippy warnings.** `cargo clippy --workspace --all-targets -- -D warnings` (or `make clippy`) must pass clean. Fix the lint, don't silence it.
- **Build outside `Documents`.** Always use a `CARGO_TARGET_DIR` under `/tmp` (the Makefile does). `Documents` is a file-provider volume that stamps Finder metadata onto build directories, and `codesign` rejects bundles built there; separate target dirs also keep parallel checkouts from colliding.
- **Rustdoc comments.** `//!` for modules, `///` for public items. The code reads top-down; the docs should too.
- **Don't weaken the security posture.** Never relax the `CurlCatalog` allowlist, never remove or bypass the pre-run confirmation dialog, never route a package name through a shell string. If a change needs any of that, it is wrong.
- **Commits.** One logical block per commit, with a clear subject. No temp files, no `.DS_Store`.

## Run the whole suite

```bash
make test     # cargo test --workspace (includes curlbrew-engine)
make clippy   # clippy with -D warnings
make engine   # release build of curlbrew-engine
make snap     # regenerate/verify headless UI captures (macOS)
make app      # full Curlbrew.app bundle, signed ad-hoc (macOS)
ael check     # spec coverage: 0 errors, 0 warnings, 100% of public symbols
cd cli && PIXEL_SKIP_DOWNLOAD=1 npm ci --no-audit --no-fund && npm run typecheck && npm run build && npm test
bash -n Scripts/install-cli.sh && ./Scripts/install-cli.sh --help
```

Open a PR only when all of them pass on your machine.

### On Linux

```bash
# The cross-platform crates, exactly what CI runs on ubuntu-latest:
cargo test -p curlbrew-core -p curlbrew-providers -p curlbrew-engine
cargo clippy -p curlbrew-core -p curlbrew-providers -p curlbrew-engine --all-targets -- -D warnings

# The CLI. PIXEL_SKIP_DOWNLOAD=1 keeps npm ci from downloading Pixel's Electron
# runtime (~300 MB): the Node tests and `npm run build` do not need it.
cd cli && PIXEL_SKIP_DOWNLOAD=1 npm ci --no-audit --no-fund && npm run build && npm test

# Preview the Linux catalog without a Linux machine:
node cli/bin/curlbrew.cjs --plain --demo-linux
node cli/bin/curlbrew.cjs --export --demo-linux
```

`cargo test --workspace` also builds `curlbrew-app` (Rune/Metal), so on Linux stick to the `-p` list above or use the `rust-linux` job's commands. Providers never read a translated locale: every read runs with `LC_ALL=C`/`LANG=C`, and the tests assert it, so a Spanish or German `apt`/`dnf`/`pacman` box behaves exactly like an English one.

## Supported managers and adding a new one

Curlbrew ships **nine** package managers: the Linux system managers **apt, dnf, pacman, flatpak** (`PackageKind::SystemPackage` and `PackageKind::Flatpak`), and **Homebrew, npm, pnpm, bun, cargo** on both platforms (`PackageKind::Formula`/`Cask`/`GlobalPackage`/`Tool`). `cargo` inventories `cargo install --list` as `PackageKind::Tool`, uses the official `https://index.crates.io` sparse index, and keeps local/git installs (`Origen: …`) out of crates.io lookups and name-based upgrades.

Which ones a machine actually shows is decided by `ProviderCatalog::make_for_platform(is_macos, locator, runner)` (`crates/curlbrew-providers/src/catalog.rs`): macOS keeps the original five, and Linux adds only the managers `locator.locate(..)` really finds, in the order `apt`, `dnf`, `pacman`, `flatpak`, `brew`.

Implement the `PackageProvider` trait from `curlbrew-core` for your manager:

1. **Availability first.** Locate the CLI with `BinaryLocator` (never `which`, never a shell). Missing managers show as unavailable, not as errors.
2. **Inventory and search.** Parse the manager's machine-readable output if it has any (like Homebrew's JSON v2). No scraping of human text when a `--json` flag exists. Inject `LC_ALL=C`/`LANG=C` on every read (`curlbrew_providers::c_locale_env`) so a localized manager cannot break your parser.
3. **Plan, don't run.** `plan_install`, `plan_uninstall`, `plan_upgrade` return a `PlannedCommand` — an `argv` vector. Validate every package name with `PackageName::is_valid`; a name is an argument, never a string. If the manager needs root, build the argv with `linux::Elevation` (never `sudo` without `-n`; the engine handles interactive `sudo -S -p "" -v` validation and private stdin piping) and detect root with `curlbrew_core::is_effective_root()` — no `unsafe`, no `libc` call of your own. Batch-wide commands override `plan_upgrade_commands` so a selection stays a single transaction.
4. **Register it** in `ProviderCatalog::make_for_platform` (`crates/curlbrew-providers/src/catalog.rs`), re-export it in `lib.rs`, add its `ProviderId` and icon in `crates/curlbrew-app`, and wire its section/demo/commands in `cli/src/core/categories.ts`, `cli/src/core/types.ts` and `cli/src/core/demo.ts`. Keep `PROVIDER_IDS`, `defaultProviderIds` and the demo catalogs exhaustive so TypeScript catches missing branches; a manager that only exists on one platform belongs in that platform's list.
5. **Fixtures and tests.** Capture the manager's real output into `Tests/Fixtures/` (the Linux set is `linux-*.txt`) and add tests to `crates/curlbrew-providers/tests/providers.rs` that parse those fixtures via `ScriptedRunner`. Cover: inventory, search, one upgrade, the refusal path when the CLI is missing, `with_privileges(.., false)` vs `true` for anything elevated, and any security guard (for example Cargo's dependency-confusion protection or Arch's partial-upgrade refusal).
6. **UI filters.** If the manager introduces a new `PackageKind`, extend the `PackageOrdering` filter tests in `crates/curlbrew-core/tests/core_tests.rs` — the "updates first" ordering must stay stable.

## Add an official curl installer

`curl | sh` installers are the one place a shell is allowed, and only through the allowlist:

1. Add the installer's exact command line, uninstall command (when it has one), `binary`, `probe_paths`/`home_relative_file` and official `docs_url` to `CurlCatalog` (`crates/curlbrew-providers/src/curl_catalog.rs`). The catalog entry documents where the app lands (`/Applications`, `~/Applications`, `~/.local/bin`) and what uninstall leaves behind. Existing examples include Magpie, Starship, mise and Zed.
2. Every catalog command flows through `AllowlistedShellRunner`, which only accepts `/bin/zsh`, `/bin/bash` or `/bin/sh` with `-lc` and one byte-identical line from the catalog (`default_shell()` chooses per OS). Anything else is refused before spawn. Keep it that way: the test suite asserts that an unknown line, another interpreter or a tampered script never runs.
3. Add tests in `crates/curlbrew-providers/tests/providers.rs`: matching entry plans the exact command, a lookalike with one character different is rejected, uninstall uses the allowlisted line, and probe paths/binary are present.

## Test the interface without a window

The Rune screens are tested headless. Before a PR that touches `curlbrew-app`:

```bash
make snap   # regenerate the PNG captures and compare
```

Also assert the view tree and `accessibility_json()` when you add a screen or a dialog: the confirmation dialog's labels are part of the app's security story, not decoration.

## Changelog

User-visible changes get a line in [CHANGELOG.md](CHANGELOG.md) under the release heading (Spanish, matching the existing entries). Bugfixes say what broke and since when; features say what a user can now do.

Changes that add public symbols also touch `.ael/system.k` (component ownership or anchors) so `ael check` stays at **0 errors, 0 warnings, 100 % coverage**; `.ael/` stays untracked in this repository.
