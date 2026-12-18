#!/usr/bin/env node
"use strict";

/**
 * curlbrew launcher.
 *
 * `--plain`, `--json` and non-TTY stdout run `dist/plain.js` directly in Node
 * (instant startup, scriptable). Everything else spawns `@zenbu-labs/pixel`,
 * which renders the interactive TUI declared by `main` in `package.json`.
 */

const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");

const args = process.argv.slice(2);
const appDir = path.resolve(__dirname, "..");

const pkg = (() => {
  try {
    return JSON.parse(fs.readFileSync(path.join(appDir, "package.json"), "utf8"));
  } catch {
    return { version: "0.0.0" };
  }
})();
const version = pkg.version || "0.0.0";

const HELP = `curlbrew: see what your macOS or Linux package managers have installed, and update it.

Usage: curlbrew [options]

  (no options)   Open the interactive view. Needs a terminal with kitty
                 graphics (Ghostty, kitty, WezTerm, Konsole, iTerm2); other
                 terminals get a simpler character view.
  --dry-run      Interactive view, but updates only pretend: nothing is executed.
  --demo         Interactive view on a made-up catalog for this machine.
                 Reads and changes nothing.
  --demo-linux   Same demo, but a made-up Linux box (apt, Flatpak, npm, cargo).
                 Combines with --demo, --plain, --json and --export.
  --plain        Print a text summary of managers, packages and updates, then exit.
  --json         Print the inventory and updates as JSON, then exit.
  --export       Print a deterministic reinstall manifest as JSON, then exit.
  -v, --version  Show the version.
  -h, --help     Show this help.

Managers: Homebrew, apt, dnf, pacman, Flatpak, npm, pnpm, bun and cargo.
`;

function main() {
  if (args.includes("-h") || args.includes("--help")) {
    process.stdout.write(HELP);
    return 0;
  }

  if (args.includes("-v") || args.includes("--version")) {
    process.stdout.write(`curlbrew ${version}\n`);
    return 0;
  }

  const known = new Set(["--dry-run", "--demo", "--demo-linux", "--plain", "--json", "--export"]);
  const unknown = args.find((arg) => !known.has(arg));
  if (unknown) {
    process.stderr.write(`curlbrew: unknown option ${unknown}\n\n${HELP}`);
    return 2;
  }

  const plain = path.join(appDir, "dist", "plain.js");
  const mainScript = path.join(appDir, "dist", "main.js");
  const wantsPlain =
    args.includes("--plain") ||
    args.includes("--json") ||
    args.includes("--export") ||
    !process.stdout.isTTY;

  if (wantsPlain) {
    if (!fs.existsSync(plain)) return notBuilt();
    require(plain)
      .runPlain(args)
      .then((code) => {
        // runPlain writes to stdout; keep the shell free of stray state.
        if (typeof code === "number" && code !== 0) process.exitCode = code;
      })
      .catch((error) => {
        process.stderr.write(`curlbrew: ${error && error.message ? error.message : error}\n`);
        process.exit(1);
      });
    return null;
  }

  if (!fs.existsSync(mainScript)) return notBuilt();

  let pixelPackage;
  try {
    pixelPackage = require.resolve("@zenbu-labs/pixel/package.json", { paths: [appDir] });
  } catch {
    process.stderr.write(
      "curlbrew: @zenbu-labs/pixel is not installed. Run: npm install\n"
    );
    return 1;
  }
  const bin = path.join(path.dirname(pixelPackage), "dist", "bin.js");
  if (!fs.existsSync(bin)) {
    process.stderr.write(`curlbrew: pixel launcher not found at ${bin}. Run: npm install\n`);
    return 1;
  }
  const result = spawnSync(process.execPath, [bin, appDir, "--", ...args], { stdio: "inherit" });
  return result.status === null ? 1 : result.status;
}

function notBuilt() {
  process.stderr.write("curlbrew: dist/ is missing. Run: npm run build\n");
  return 1;
}

const code = main();
if (typeof code === "number") process.exit(code);
