#!/usr/bin/env bash
#
# Installs Curlbrew CLI (the Rust engine + the Pixel/React CLI) for this user.
#
#   Scripts/install-cli.sh              build everything and install
#   Scripts/install-cli.sh --uninstall  remove the install and its symlink
#   Scripts/install-cli.sh --skip-build reuse cli/dist (already compiled)
#
# Layout (same idea as fix-storage, no sudo, nothing outside $HOME):
#
#   ~/.curlbrew-cli/
#     bin/curlbrew.cjs            launcher
#     bin/curlbrew-engine         NDJSON engine (Rust)
#     dist/                       compiled TypeScript
#     node_modules/               @zenbu-labs/pixel, react, …
#     package.json
#   ~/.local/bin/curlbrew -> ~/.curlbrew-cli/bin/curlbrew.cjs
#
# Env overrides: CURLBREW_HOME, CURLBREW_BIN_DIR, CARGO_TARGET_DIR,
# CURLBREW_SKIP_PIXEL_DOWNLOAD.

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_DIR="$REPO_ROOT/cli"
INSTALL_DIR="${CURLBREW_HOME:-$HOME/.curlbrew-cli}"
BIN_DIR="${CURLBREW_BIN_DIR:-$HOME/.local/bin}"
LINK="$BIN_DIR/curlbrew"
TARGET_DIR="${CARGO_TARGET_DIR:-/tmp/curlbrew-cargo-target}"
OS="$(uname -s)"

if [ -t 1 ]; then
  BOLD="$(printf '\033[1m')"
  DIM="$(printf '\033[2m')"
  GREEN="$(printf '\033[32m')"
  AMBER="$(printf '\033[33m')"
  RED="$(printf '\033[31m')"
  RESET="$(printf '\033[0m')"
else
  BOLD=""; DIM=""; GREEN=""; AMBER=""; RED=""; RESET=""
fi

say() { printf '%s\n' "$*"; }
step() { printf '%s==>%s %s\n' "$BOLD" "$RESET" "$*"; }
warn() { printf '%s!%s %s\n' "$AMBER" "$RESET" "$*" >&2; }
die() { printf '%serror:%s %s\n' "$RED" "$RESET" "$*" >&2; exit 1; }

usage() {
  cat <<'EOF'
Installs Curlbrew CLI for the current user.

Usage: Scripts/install-cli.sh [--uninstall] [--skip-build] [--skip-engine] [--help]

  (no options)   Build curlbrew-engine (release) and the CLI, then install both
                 into ~/.curlbrew-cli and link ~/.local/bin/curlbrew.
  --uninstall    Remove ~/.curlbrew-cli and the ~/.local/bin/curlbrew symlink.
  --skip-build   Do not run npm install/npm run build; reuse cli/dist and
                 cli/node_modules as they are.
  --skip-engine  Do not build or install curlbrew-engine (CLI only).
  -h, --help     Show this help.

Environment:
  CURLBREW_HOME      install directory (default: ~/.curlbrew-cli)
  CURLBREW_BIN_DIR   symlink directory (default: ~/.local/bin)
  CARGO_TARGET_DIR   cargo target dir (default: /tmp/curlbrew-cargo-target)
  CURLBREW_SKIP_PIXEL_DOWNLOAD=1
                     export PIXEL_SKIP_DOWNLOAD=1 during npm dependency installation
EOF
}

node_major() {
  node -p 'process.versions.node.split(".")[0]' 2>/dev/null || echo 0
}

check_prerequisites() {
  local skip_build="${1:-0}"
  local install_hint="Install Node.js >= 20.11 from https://nodejs.org"
  case "$OS" in
    Darwin) install_hint="Install Node.js >= 20.11 with: brew install node" ;;
    Linux) install_hint="Install Node.js >= 20.11 with apt, dnf or pacman, or from https://nodejs.org" ;;
  esac
  command -v node >/dev/null 2>&1 || die "node is required (>= 20.11). $install_hint"
  command -v npm >/dev/null 2>&1 || die "npm is required. It ships with Node.js."
  local major
  major="$(node_major)"
  if [ "${major:-0}" -lt 20 ]; then
    die "node $(node -v 2>/dev/null) is too old; Curlbrew CLI needs >= 20.11. $install_hint"
  fi
  if [ "$OS" = "Linux" ] && [ "$skip_build" != "1" ] && [ "${CURLBREW_SKIP_PIXEL_DOWNLOAD:-0}" != "1" ]; then
    command -v unzip >/dev/null 2>&1 || die "unzip is required on Linux to unpack @zenbu-labs/pixel. Install it with: sudo apt install unzip (or dnf/pacman)."
  fi
}

install_engine() {
  if [ ! -f "$REPO_ROOT/crates/curlbrew-engine/Cargo.toml" ]; then
    warn "crates/curlbrew-engine not found; installing the CLI without the engine binary."
    warn "  The interactive view and --plain need it: run 'make engine' and reinstall."
    return 1
  fi
  command -v cargo >/dev/null 2>&1 || die "cargo is required to build curlbrew-engine. Install Rust from https://rustup.rs"
  step "Building curlbrew-engine (release)"
  (
    cd "$REPO_ROOT"
    CARGO_TARGET_DIR="$TARGET_DIR" cargo build --release -p curlbrew-engine
  ) || die "cargo build --release -p curlbrew-engine failed"
  return 0
}

#
# Called from `main` *after* `stage`, never from `build_cli`: the probe looks at
# $INSTALL_DIR/node_modules/@zenbu-labs/pixel, which only exists once the runtime dependencies
# have been copied into the install (and `--skip-build` never builds them at all).
warn_pixel_apparmor() {
  [ "$OS" = "Linux" ] || return 0
  local apparmor_script="$INSTALL_DIR/node_modules/@zenbu-labs/pixel/scripts/apparmor.sh"
  [ -f "$apparmor_script" ] || return 0

  local ubuntu_2404_or_newer=0
  if [ -r /etc/os-release ] && (
    . /etc/os-release
    version="${VERSION_ID:-0}"
    [ "${ID:-}" = "ubuntu" ] && [ "${version%%.*}" -ge 24 ] 2>/dev/null
  ); then
    ubuntu_2404_or_newer=1
  fi
  local restrict_unprivileged_userns
  restrict_unprivileged_userns="$(sysctl -n kernel.apparmor_restrict_unprivileged_userns 2>/dev/null || true)"
  if [ "$ubuntu_2404_or_newer" = "1" ] || [ "$restrict_unprivileged_userns" = "1" ]; then
    warn "AppArmor may block Pixel on Ubuntu 24.04+ or when unprivileged user namespaces are restricted."
    warn "If Pixel does not start, enable its profile with: sudo bash \"$apparmor_script\""
  fi
}

build_cli() {
  if [ "${CURLBREW_SKIP_PIXEL_DOWNLOAD:-0}" = "1" ]; then
    export PIXEL_SKIP_DOWNLOAD=1
  fi
  step "Installing CLI dependencies"
  # Keep TMPDIR on the same filesystem as cli/node_modules: on Linux, /tmp is often a
  # separate tmpfs mount, which makes @zenbu-labs/pixel's postinstall fs.renameSync fail
  # with EXDEV (cross-device link not permitted).
  (
    cli_tmp="$(mktemp -d "$CLI_DIR/.curlbrew-tmp.XXXXXX")"
    trap 'rm -rf "$cli_tmp"' EXIT
    export TMPDIR="$cli_tmp"
    cd "$CLI_DIR"
    if [ -f package-lock.json ]; then
      npm ci --no-audit --no-fund
    else
      npm install --no-audit --no-fund
    fi
  ) || die "npm install failed in cli/"
  step "Compiling the CLI"
  (
    cd "$CLI_DIR"
    npm run build
  ) || die "npm run build failed in cli/"
}

resolve_engine_binary() {
  local detected=""
  if command -v cargo >/dev/null 2>&1; then
    detected="$(
      cd "$REPO_ROOT" &&
      CARGO_TARGET_DIR="$TARGET_DIR" cargo metadata --no-deps --format-version 1 2>/dev/null |
        node -e 'let s="";process.stdin.on("data",d=>s+=d);process.stdin.on("end",()=>{try{console.log(JSON.parse(s).target_directory||"")}catch{}})' 2>/dev/null || true
    )"
  fi
  if [ -n "$detected" ] && [ -x "$detected/release/curlbrew-engine" ]; then
    printf '%s\n' "$detected/release/curlbrew-engine"
    return 0
  fi
  local best=""
  local candidate
  for candidate in "$TARGET_DIR/release/curlbrew-engine" "$REPO_ROOT/target/release/curlbrew-engine"; do
    if [ -x "$candidate" ]; then
      if [ -z "$best" ] || [ "$candidate" -nt "$best" ]; then
        best="$candidate"
      fi
    fi
  done
  [ -n "$best" ] || return 1
  printf '%s\n' "$best"
}

stage() {
  local engine_built="$1"
  local stage_dir="$INSTALL_DIR.new.$$"
  rm -rf "$stage_dir"
  mkdir -p "$stage_dir/bin" "$stage_dir/dist"

  step "Staging $INSTALL_DIR"
  cp "$CLI_DIR/package.json" "$stage_dir/package.json"
  if [ -f "$CLI_DIR/package-lock.json" ]; then
    cp "$CLI_DIR/package-lock.json" "$stage_dir/package-lock.json"
  fi
  if [ -f "$REPO_ROOT/LICENSE" ]; then cp "$REPO_ROOT/LICENSE" "$stage_dir/LICENSE"; fi
  if [ -f "$REPO_ROOT/README.md" ]; then cp "$REPO_ROOT/README.md" "$stage_dir/README.md"; fi

  cp "$CLI_DIR/bin/curlbrew.cjs" "$stage_dir/bin/curlbrew.cjs"
  chmod +x "$stage_dir/bin/curlbrew.cjs"
  cp -R "$CLI_DIR/dist/." "$stage_dir/dist/"

  if [ -d "$CLI_DIR/node_modules" ]; then
    # The Pixel runtime is ~300 MB of already-downloaded Electron; copying it is
    # far faster (and works offline) compared with a second npm install.
    step "Copying runtime dependencies"
    cp -R "$CLI_DIR/node_modules" "$stage_dir/node_modules"
  else
    step "Installing runtime dependencies"
    ( cd "$stage_dir" && npm install --omit=dev --no-audit --no-fund ) || die "npm install --omit=dev failed"
  fi

  if [ "$engine_built" = "1" ]; then
    local engine_bin
    engine_bin="$(resolve_engine_binary)" || die "curlbrew-engine binary not found in $TARGET_DIR/release or $REPO_ROOT/target/release"
    cp "$engine_bin" "$stage_dir/bin/curlbrew-engine"
    chmod +x "$stage_dir/bin/curlbrew-engine"
  fi

  rm -rf "$INSTALL_DIR"
  mv "$stage_dir" "$INSTALL_DIR"
}

link() {
  mkdir -p "$BIN_DIR"
  ln -sfn "$INSTALL_DIR/bin/curlbrew.cjs" "$LINK"
  chmod +x "$LINK"
  step "Linked $LINK"
}

smoke() {
  step "Checking the install"
  "$LINK" --version >/dev/null || die "the launcher failed to run"
  node "$LINK" --help >/dev/null || die "the launcher --help failed"
  if [ -x "$INSTALL_DIR/bin/curlbrew-engine" ]; then
    "$INSTALL_DIR/bin/curlbrew-engine" --version >/dev/null || warn "curlbrew-engine --version failed"
  fi
  "$LINK" --demo --json >/dev/null || warn "the demo scan failed (the TUI may still work)"
  case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *) warn "$BIN_DIR is not on your PATH. Add it, e.g. in ~/.zshrc:"
       say   "    export PATH=\"\$HOME/.local/bin:\$PATH\"" ;;
  esac
}

uninstall() {
  if [ -L "$LINK" ]; then
    local target
    target="$(readlink "$LINK")"
    case "$target" in
      "$INSTALL_DIR"/*) rm -f "$LINK"; step "Removed $LINK" ;;
      *) warn "$LINK points to $target, not to $INSTALL_DIR; leaving it alone" ;;
    esac
  elif [ -e "$LINK" ]; then
    warn "$LINK is a regular file, not a symlink; leaving it alone"
  fi
  if [ -d "$INSTALL_DIR" ]; then
    rm -rf "$INSTALL_DIR"
    step "Removed $INSTALL_DIR"
  else
    say "Nothing to remove at $INSTALL_DIR"
  fi
}

main() {
  local engine_built="0"
  local skip_build="0"
  local skip_engine="0"
  while [ "$#" -gt 0 ]; do
    case "$1" in
      -h|--help) usage; exit 0 ;;
      -u|--uninstall) uninstall; exit 0 ;;
      --skip-build) skip_build="1" ;;
      --skip-engine) skip_engine="1" ;;
      *) die "unknown option $1 (try --help)" ;;
    esac
    shift
  done

  say "${BOLD}curlbrew${RESET} ${DIM}installing into $INSTALL_DIR${RESET}"
  check_prerequisites "$skip_build"

  if [ "$skip_engine" = "0" ]; then
    if install_engine; then engine_built="1"; fi
  else
    warn "skipping curlbrew-engine: the interactive view will need it later"
  fi

  if [ "$skip_build" = "0" ]; then
    build_cli
  else
    [ -f "$CLI_DIR/dist/plain.js" ] || die "cli/dist/plain.js is missing; run: cd cli && npm run build"
    step "Reusing the existing cli/dist build"
  fi

  stage "$engine_built"
  link
  smoke

  # Now that the runtime dependencies live in $INSTALL_DIR, warn if Pixel needs its AppArmor
  # profile. Runs on fresh installs and on `--skip-build` updates alike.
  warn_pixel_apparmor

  say ""
  say "${GREEN}Done.${RESET} Run ${BOLD}curlbrew${RESET} for the interactive view."
  say "  ${DIM}curlbrew --demo${RESET}        made-up catalog, changes nothing"
  say "  ${DIM}curlbrew --dry-run${RESET}     real inventory, nothing executed"
  case "$OS" in
    Darwin) say "  ${DIM}Terminales: Ghostty, kitty, WezTerm, iTerm2 y Rex.${RESET}" ;;
    Linux) say "  ${DIM}Terminales: Ghostty, kitty, WezTerm, Konsole y Warp.${RESET}" ;;
  esac
  say "  ${DIM}Usa --plain, --json o --export en cualquier terminal o SSH.${RESET}"
}

main "$@"
