# Contributing to Curlbrew

Thanks for wanting to help. This page is the practical path from clone to merged PR; the architecture behind it is in [DOCUMENTATION.md](DOCUMENTATION.md), and the release history in [CHANGELOG.md](CHANGELOG.md).

## Local requirements

- macOS on **Apple Silicon** (the app is arm64-only, and the tests spawn real `/bin` tools).
- A Rust toolchain (`rustup`; the project builds with rustc 1.100, edition 2024).
- For the CLI (`cli/`): Node.js 20.11+ (`brew install node`).
- Optional: `create-dmg` (`brew install create-dmg`) if you want to build the disk image.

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
make snap     # regenerate/verify headless UI captures
make app      # full Curlbrew.app bundle, signed ad-hoc
cd cli && npm run typecheck && npm run build && npm test
```

Open a PR only when all of them pass on your machine.

## Add a new package manager

Implement the `PackageProvider` trait from `curlbrew-core` for your manager:

1. **Availability first.** Locate the CLI with `BinaryLocator` (never `which`, never a shell). Missing managers show as unavailable, not as errors.
2. **Inventory and search.** Parse the manager's machine-readable output if it has any (like Homebrew's JSON v2). No scraping of human text when a `--json` flag exists.
3. **Plan, don't run.** `plan_install`, `plan_uninstall`, `plan_upgrade` return a `PlannedCommand` — an `argv` vector. Validate every package name with `PackageName::is_valid`; a name is an argument, never a string.
4. **Register it** in `ProviderCatalog` (`crates/curlbrew-providers`).
5. **Fixtures and tests.** Capture the manager's real output into `Tests/Fixtures/` and add tests to `crates/curlbrew-providers/tests/providers.rs` that parse those fixtures via `ScriptedRunner`. Cover: inventory, search, one upgrade, and the refusal path when the CLI is missing.
6. **UI filters.** If the manager introduces a new `PackageKind`, extend the `PackageOrdering` filter tests in `crates/curlbrew-core/tests/core_tests.rs` — the "updates first" ordering must stay stable.

## Add an official curl installer

`curl | sh` installers are the one place a shell is allowed, and only through the allowlist:

1. Add the installer's exact command line and its uninstall command to `CurlCatalog` (`crates/curlbrew-providers/src/curl_catalog.rs`). The catalog entry documents where the app lands (`/Applications`, `~/Applications`, `~/.local/bin`) and what uninstall leaves behind.
2. Every catalog command flows through `AllowlistedShellRunner`; anything not in the catalog is refused before spawn. Keep it that way: the test suite asserts that an unknown line never runs.
3. Add tests: matching entry plans the exact command, a lookalike with one character different is rejected, and uninstall uses the allowlisted line.

## Test the interface without a window

The Rune screens are tested headless. Before a PR that touches `curlbrew-app`:

```bash
make snap   # regenerate the PNG captures and compare
```

Also assert the view tree and `accessibility_json()` when you add a screen or a dialog: the confirmation dialog's labels are part of the app's security story, not decoration.

## Changelog

User-visible changes get a line in [CHANGELOG.md](CHANGELOG.md) under the release heading (Spanish, matching the existing entries). Bugfixes say what broke and since when; features say what a user can now do.
