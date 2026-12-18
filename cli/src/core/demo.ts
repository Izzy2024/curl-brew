/**
 * The `--demo` backend: a realistic made-up macOS catalog.
 *
 * Standalone by design — no Rust binary, no network, no reads and no writes on
 * this machine. It implements the same {@link BackendClient} contract as the
 * NDJSON engine client, including the server-side guarantees the UI relies on:
 * `execute` re-plans the semantic action and refuses to run when
 * `expected_commands` does not match the plan verbatim.
 */

import type {
  ActionSpec,
  BackendClient,
  CurlInstallerStatus,
  DownloadProgress,
  EngineEvent,
  InstalledPackage,
  PackageDetails,
  PackageKind,
  PackageUpgrade,
  PlanResult,
  PlannedCommandDto,
  ProviderId,
  ProviderSnapshot,
  RemotePackage,
} from "./types";

const BREW = "/opt/homebrew/bin/brew";
const NPM = "/opt/homebrew/bin/npm";
const PNPM = "~/.local/share/pnpm/pnpm";
const BUN = "~/.bun/bin/bun";
const CARGO = "~/.cargo/bin/cargo";
const ZSH = "/bin/zsh";

const DEMO_VERSION = "1.0.3";

// ---------------------------------------------------------------------------
// Catalog
// ---------------------------------------------------------------------------

interface DemoState {
  snapshots: Record<ProviderId, ProviderSnapshot>;
  packages: Record<ProviderId, InstalledPackage[]>;
  upgrades: PackageUpgrade[];
  installers: CurlInstallerStatus[];
  details: Record<string, { homepage: string; dependencies: string[] }>;
  remote: Record<ProviderId, RemotePackage[]>;
}

function identity(provider: ProviderId, kind: PackageKind, name: string): string {
  return `${provider}\t${kind}\t${name}`;
}

function installed(
  provider: ProviderId,
  kind: PackageKind,
  name: string,
  version: string,
  summary: string,
  location: string | null
): InstalledPackage {
  return { id: identity(provider, kind, name), name, version, provider, kind, summary, location };
}

function remote(
  provider: ProviderId,
  kind: PackageKind,
  name: string,
  version: string,
  summary: string
): RemotePackage {
  return { id: identity(provider, kind, name), name, version, summary, provider, kind };
}

function upgrade(
  provider: ProviderId,
  kind: PackageKind,
  name: string,
  installedVersion: string,
  availableVersion: string,
  pinned = false
): PackageUpgrade {
  return {
    id: identity(provider, kind, name),
    name,
    provider,
    kind,
    installed_version: installedVersion,
    available_version: availableVersion,
    pinned,
  };
}

function installer(
  id: string,
  name: string,
  summary: string,
  command: string,
  docsUrl: string,
  presence: { installed: boolean; path?: string | null; version?: string | null },
  uninstallCommand: string | null = null
): CurlInstallerStatus {
  return {
    id,
    name,
    summary,
    command,
    docs_url: docsUrl,
    uninstall_command: uninstallCommand,
    installed: presence.installed,
    path: presence.path ?? null,
    version: presence.version ?? null,
  };
}

function homebrewPackages(): InstalledPackage[] {
  const formula = (name: string, version: string, summary: string): InstalledPackage =>
    installed(
      "homebrew",
      "formula",
      name,
      version,
      summary,
      `/opt/homebrew/Cellar/${name}/${version}`
    );
  const cask = (name: string, version: string, summary: string): InstalledPackage =>
    installed("homebrew", "cask", name, version, summary, `/opt/homebrew/Caskroom/${name}/${version}`);
  return [
    formula("jq", "1.7.1", "Lightweight and flexible command-line JSON processor"),
    formula("ripgrep", "14.1.0", "Search tool like grep and The Silver Searcher"),
    formula("fd", "10.2.0", "Simple, fast and user-friendly alternative to find"),
    formula("bat", "0.24.0", "Clone of cat(1) with syntax highlighting and Git integration"),
    formula("fzf", "0.56.0", "Command-line fuzzy finder written in Go"),
    formula("gh", "2.62.0", "GitHub command-line tool"),
    formula("git", "2.47.0", "Distributed revision control system"),
    formula("node", "23.3.0", "Platform built on V8 to build network applications"),
    formula("python@3.12", "3.12.8", "Interpreted, interactive, object-oriented language"),
    formula("openssl@3", "3.4.0", "Cryptography and SSL/TLS toolkit"),
    formula("sqlite", "3.47.0", "Command-line interface for SQLite"),
    formula("wget", "1.25.0", "Internet file retriever"),
    formula("htop", "3.3.0", "Improved top (interactive process viewer)"),
    formula("neovim", "0.10.2", "Ambitious Vim-fork focused on extensibility and agility"),
    formula("starship", "1.20.1", "Cross-shell prompt for astronauts"),
    formula("zoxide", "0.9.6", "Faster way to navigate your filesystem"),
    formula("eza", "0.20.0", "Modern, maintained replacement for ls"),
    formula("tree", "2.1.1", "Display directories as trees (with optional color/HTML output)"),
    formula("coreutils", "9.5", "GNU File, Shell, and Text utilities"),
    formula("oniguruma", "6.9.9", "Regular expressions library"),
    formula("libpq", "17.1", "Postgres client library (libpq)"),
    formula("pkg-config", "0.29.2", "Manage compile and link flags for libraries"),
    formula("readline", "8.2.13", "Library for command-line editing"),
    formula("watchman", "2024.11.18.00", "Watch files and take action when they change"),
    cask("ghostty", "1.0.1", "Terminal emulator that uses platform-native UI and GPU acceleration"),
    cask("raycast", "1.88.0", "Control your tools with a few keystrokes"),
    cask("arc", "1.61.0", "Chromium based browser, rebuilt to be more personal"),
    cask("spotify", "1.2.45", "Music streaming service"),
    cask("docker", "4.36.0", "App to build and share containerized applications"),
    cask("visual-studio-code", "1.95.3", "Open-source code editor"),
    cask("rectangle", "0.85", "Move and resize windows using keyboard shortcuts or snap areas"),
    cask("1password", "8.10.50", "Password manager that keeps all passwords secure behind one password"),
    cask("slack", "4.41.0", "Team communication and collaboration software"),
    cask("figma", "124.6.0", "Collaborative interface design tool"),
  ];
}

function npmPackages(): InstalledPackage[] {
  const global = (name: string, version: string, summary: string, folder?: string): InstalledPackage =>
    installed(
      "npm",
      "globalPackage",
      name,
      version,
      summary,
      `/opt/homebrew/lib/node_modules/${folder ?? name}`
    );
  return [
    global("typescript", "5.7.2", "TypeScript is a language for application-scale JavaScript"),
    global("npm", "10.9.0", "Package manager for JavaScript"),
    global("pnpm", "9.14.0", "Fast, disk space efficient package manager"),
    global("@anthropic-ai/claude-code", "0.2.30", "Terminal coding agent for Claude"),
    global("eslint", "9.16.0", "An AST-based pattern checker for JavaScript"),
    global("prettier", "3.4.1", "Prettier is an opinionated code formatter"),
    global("vercel", "39.1.0", "The command-line interface for Vercel"),
    global("serve", "14.2.3", "Static file serving and directory listing"),
  ];
}

function pnpmPackages(): InstalledPackage[] {
  const global = (name: string, version: string, summary: string): InstalledPackage =>
    installed(
      "pnpm",
      "globalPackage",
      name,
      version,
      summary,
      `~/.local/share/pnpm/global/5/node_modules/${name}`
    );
  return [
    global("turbo", "2.3.3", "The build system that makes ship happen"),
    global("@nestjs/cli", "10.4.5", "Nest - modern, fast, powerful node.js web framework CLI"),
    global("tsx", "4.19.2", "TypeScript Execute: run TypeScript with no configuration"),
    global("zx", "8.2.0", "A tool for writing better scripts"),
  ];
}

function bunPackages(): InstalledPackage[] {
  const global = (name: string, version: string, summary: string): InstalledPackage =>
    installed(
      "bun",
      "globalPackage",
      name,
      version,
      summary,
      `~/.bun/install/global/node_modules/${name}`
    );
  return [
    global("@biomejs/biome", "1.9.4", "Formatter and linter for JavaScript, TypeScript and JSON"),
    global("wrangler", "3.92.0", "Command-line interface for Cloudflare Workers"),
    global("drizzle-kit", "0.28.2", "Drizzle ORM kit: migrations and introspection"),
    global("hono", "4.6.12", "Ultrafast web framework for the edge"),
  ];
}

function cargoPackages(): InstalledPackage[] {
  return [
    installed("cargo", "tool", "ripgrep", "14.1.1", "Line-oriented search tool", "~/.cargo/bin/rg"),
    installed("cargo", "tool", "bat", "0.24.0", "Clone of cat with syntax highlighting", "~/.cargo/bin/bat"),
  ];
}

function snapshots(packages: Record<ProviderId, InstalledPackage[]>): Record<ProviderId, ProviderSnapshot> {
  const snapshot = (
    id: ProviderId,
    name: string,
    version: string,
    binary: string
  ): ProviderSnapshot => ({
    id,
    name,
    status: "available",
    version,
    binary,
    expected_binary: null,
    error: null,
    package_count: packages[id].length,
    load_error: null,
  });
  return {
    homebrew: snapshot("homebrew", "Homebrew", "Homebrew 4.4.2", BREW),
    npm: snapshot("npm", "npm", "10.9.0", NPM),
    pnpm: snapshot("pnpm", "pnpm", "9.14.2", PNPM),
    bun: snapshot("bun", "bun", "1.1.38", BUN),
    cargo: snapshot("cargo", "cargo", "1.85.0", CARGO),
  };
}

function demoInstallers(): CurlInstallerStatus[] {
  return [
    installer(
      "homebrew",
      "Homebrew",
      "Gestor de paquetes del sistema en macOS.",
      '/bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"',
      "https://brew.sh",
      { installed: true, path: "/opt/homebrew/bin/brew", version: "4.4.2" }
    ),
    installer(
      "bun",
      "Bun",
      "Runtime y gestor de paquetes JavaScript.",
      "curl -fsSL https://bun.com/install | bash",
      "https://bun.sh/docs/installation",
      { installed: true, path: "~/.bun/bin/bun", version: "1.1.38" }
    ),
    installer(
      "pnpm",
      "pnpm",
      "Gestor de paquetes JavaScript con almacén compartido.",
      "curl -fsSL https://get.pnpm.io/install.sh | sh -",
      "https://pnpm.io/installation",
      { installed: true, path: "~/.local/share/pnpm/pnpm", version: "9.14.2" }
    ),
    installer(
      "nvm",
      "nvm",
      "Varias versiones de Node.js por usuario. Es una función del shell, no un binario.",
      "curl -o- https://raw.githubusercontent.com/nvm-sh/nvm/v0.41.0/install.sh | bash",
      "https://github.com/nvm-sh/nvm",
      { installed: true, path: "~/.nvm/nvm.sh", version: null }
    ),
    installer(
      "rustup",
      "rustup",
      "Instalador de Rust y Cargo.",
      "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh",
      "https://rustup.rs",
      { installed: true, path: "~/.cargo/bin/rustup", version: "1.27.1" }
    ),
    installer(
      "uv",
      "uv",
      "Gestor de Python y de herramientas pipx.",
      "curl -LsSf https://astral.sh/uv/install.sh | sh",
      "https://docs.astral.sh/uv/getting-started/installation/",
      { installed: true, path: "~/.local/bin/uv", version: "0.5.11" }
    ),
    installer(
      "deno",
      "Deno",
      "Runtime de JavaScript y TypeScript.",
      "curl -fsSL https://deno.land/install.sh | sh",
      "https://docs.deno.com/runtime/getting_started/installation/",
      { installed: false }
    ),
    installer(
      "volta",
      "Volta",
      "Versiones fijadas de Node, npm y pnpm por proyecto.",
      "curl https://get.volta.sh | bash",
      "https://docs.volta.sh/guide/getting-started",
      { installed: false }
    ),
    installer(
      "nix",
      "Nix",
      "Gestor de paquetes declarativo y reproducible.",
      "curl --proto '=https' --tlsv1.2 -L https://nixos.org/nix/install | sh",
      "https://nixos.org/download/",
      { installed: false }
    ),
    installer(
      "sdkman",
      "SDKMAN!",
      "Versiones de SDKs de la JVM. Es una función del shell, no un binario.",
      'curl -s "https://get.sdkman.io" | bash',
      "https://sdkman.io/install",
      { installed: false }
    ),
    installer(
      "magpie",
      "Magpie",
      "Lo instala el curl de usemagpie.ai: magpie.app en /Applications (o en ~/Applications) y el comando en ~/.local/bin. Los ajustes quedan en ~/.config/magpie.",
      "curl -fsSL https://usemagpie.ai/install.sh | sh",
      "https://usemagpie.ai",
      { installed: true, path: "/Applications/magpie.app/Contents/MacOS/magpie", version: "0.9.1" },
      "curl -fsSL https://usemagpie.ai/install.sh | sh -s -- --uninstall"
    ),
  ];
}

function demoRemote(): Record<ProviderId, RemotePackage[]> {
  const brew = (kind: PackageKind) => (name: string, version: string, summary: string) =>
    remote("homebrew", kind, name, version, summary);
  const formula = brew("formula");
  const cask = brew("cask");
  const node = (provider: ProviderId) => (name: string, version: string, summary: string) =>
    remote(provider, "globalPackage", name, version, summary);
  const npm = node("npm");
  const pnpm = node("pnpm");
  const bun = node("bun");
  return {
    homebrew: [
      formula("fd", "10.2.0", "Simple, fast and user-friendly alternative to find"),
      formula("ripgrep", "14.1.1", "Search tool like grep and The Silver Searcher"),
      formula("tealdeer", "1.7.1", "Very fast implementation of tldr in Rust"),
      formula("dust", "1.1.1", "More intuitive version of du in rust"),
      formula("bottom", "0.10.0", "Cross-platform graphical process/system monitor"),
      formula("git-delta", "0.18.2", "Syntax-highlighting pager for git and diff output"),
      formula("zellij", "0.41.2", "Terminal workspace with batteries included"),
      formula("yazi", "0.4.2", "Blazing fast terminal file manager written in Rust"),
      formula("atuin", "18.3.0", "Magic shell history"),
      formula("mise", "2024.12.1", "Polyglot tool version manager"),
      formula("zoxide", "0.9.6", "Faster way to navigate your filesystem"),
      formula("jq", "1.8.0", "Lightweight and flexible command-line JSON processor"),
      cask("zen-browser", "1.0.2-a.5", "Firefox based browser with a focus on privacy"),
      cask("warp", "0.2024.12.03", "Rust-based terminal"),
    ],
    npm: [
      npm("pnpm", "9.14.2", "Fast, disk space efficient package manager"),
      npm("npm-check-updates", "17.1.11", "Find newer versions of dependencies than what your package.json allows"),
      npm("nodemon", "3.1.7", "Simple monitor script for use during development"),
      npm("http-server", "14.1.1", "A simple zero-configuration command-line http server"),
      npm("degit", "2.8.4", "Straightforward project scaffolding"),
      npm("taze", "0.18.0", "A modern CLI tool that keeps your dependencies fresh"),
      npm("@biomejs/biome", "1.9.4", "Formatter and linter for JavaScript, TypeScript and JSON"),
      npm("oxlint", "0.15.3", "Linter for JavaScript and TypeScript"),
      npm("knip", "5.39.2", "Find unused files, dependencies and exports"),
      npm("tsx", "4.19.2", "TypeScript Execute: run TypeScript with no configuration"),
    ],
    pnpm: [
      pnpm("pnpm", "9.14.2", "Fast, disk space efficient package manager"),
      pnpm("turbo", "2.3.4", "The build system that makes ship happen"),
      pnpm("tsx", "4.19.2", "TypeScript Execute: run TypeScript with no configuration"),
      pnpm("zx", "8.2.0", "A tool for writing better scripts"),
      pnpm("taze", "0.18.0", "A modern CLI tool that keeps your dependencies fresh"),
      pnpm("verdaccio", "6.0.5", "A lightweight private npm proxy registry"),
    ],
    bun: [
      bun("wrangler", "3.93.0", "Command-line interface for Cloudflare Workers"),
      bun("hono", "4.6.12", "Ultrafast web framework for the edge"),
      bun("drizzle-kit", "0.28.2", "Drizzle ORM kit: migrations and introspection"),
      bun("bun-types", "1.1.38", "Type definitions for Bun"),
      bun("elysia", "1.1.26", "Fast, and friendly Bun web framework"),
      bun("@biomejs/biome", "1.9.4", "Formatter and linter for JavaScript, TypeScript and JSON"),
    ],
    cargo: [
      remote("cargo", "tool", "ripgrep", "14.1.2", "Line-oriented search tool"),
      remote("cargo", "tool", "bat", "0.24.0", "Clone of cat with syntax highlighting"),
      remote("cargo", "tool", "fd-find", "10.2.0", "Simple, fast alternative to find"),
      remote("cargo", "tool", "cargo-audit", "0.21.0", "Audit Cargo.lock for security vulnerabilities"),
    ],
  };
}

function demoDetails(): Record<string, { homepage: string; dependencies: string[] }> {
  return {
    jq: { homepage: "https://jqlang.github.io/jq/", dependencies: ["oniguruma"] },
    "ripgrep": { homepage: "https://github.com/BurntSushi/ripgrep", dependencies: [] },
    fd: { homepage: "https://github.com/sharkdp/fd", dependencies: [] },
    bat: { homepage: "https://github.com/sharkdp/bat", dependencies: [] },
    neovim: { homepage: "https://neovim.io", dependencies: ["luajit", "tree-sitter"] },
    ghostty: { homepage: "https://ghostty.org", dependencies: [] },
    docker: { homepage: "https://www.docker.com", dependencies: [] },
    typescript: { homepage: "https://www.typescriptlang.org", dependencies: [] },
    turbo: { homepage: "https://turbo.build", dependencies: [] },
    wrangler: { homepage: "https://developers.cloudflare.com/workers/wrangler/", dependencies: [] },
    magpie: { homepage: "https://usemagpie.ai", dependencies: [] },
    rustup: { homepage: "https://rustup.rs", dependencies: [] },
    uv: { homepage: "https://docs.astral.sh/uv/", dependencies: [] },
  };
}

function createState(): DemoState {
  const packages: Record<ProviderId, InstalledPackage[]> = {
    homebrew: homebrewPackages(),
    npm: npmPackages(),
    pnpm: pnpmPackages(),
    bun: bunPackages(),
    cargo: cargoPackages(),
  };
  const upgrades: PackageUpgrade[] = [
    upgrade("homebrew", "formula", "jq", "1.7.1", "1.8.0"),
    upgrade("homebrew", "formula", "neovim", "0.10.2", "0.10.3"),
    upgrade("homebrew", "cask", "ghostty", "1.0.1", "1.1.0"),
    upgrade("homebrew", "formula", "libpq", "17.1", "17.2", true),
    upgrade("npm", "globalPackage", "typescript", "5.7.2", "5.7.3"),
    upgrade("pnpm", "globalPackage", "turbo", "2.3.3", "2.3.4"),
    upgrade("bun", "globalPackage", "wrangler", "3.92.0", "3.93.0"),
  ];
  return {
    packages,
    upgrades,
    installers: demoInstallers(),
    details: demoDetails(),
    remote: demoRemote(),
    snapshots: snapshots(packages),
  };
}

// ---------------------------------------------------------------------------
// Plan + command rendering
// ---------------------------------------------------------------------------

function quoteArg(arg: string): string {
  if (arg.length === 0 || /[\s"']/.test(arg)) {
    return `"${arg.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;
  }
  return arg;
}

function command(argv: string[], summary: string): PlannedCommandDto {
  return { display: argv.map(quoteArg).join(" "), summary, argv };
}

function validPackageName(name: string): boolean {
  const length = [...name].length;
  if (length < 1 || length > 200) return false;
  const first = [...name][0];
  if (first === "-" || first === "." || first === "/") return false;
  if (name.includes("..") || name.includes("//")) return false;
  return [...name].every((char) => /[A-Za-z0-9@._+\/-]/.test(char));
}

function asProviderId(provider: string): ProviderId {
  switch (provider) {
    case "homebrew":
    case "npm":
    case "pnpm":
    case "bun":
    case "cargo":
      return provider;
    default:
      throw new Error(`gestor desconocido: ${provider}`);
  }
}

function providerBinary(provider: ProviderId): string {
  switch (provider) {
    case "homebrew":
      return BREW;
    case "npm":
      return NPM;
    case "pnpm":
      return PNPM;
    case "bun":
      return BUN;
    case "cargo":
      return CARGO;
  }
}

function brewFlag(kind: PackageKind): string {
  return kind === "cask" ? "--cask" : "--formula";
}

function shellCommand(line: string, summary: string): PlannedCommandDto {
  return command([ZSH, "-lc", line], summary);
}

function findPackage(state: DemoState, provider: ProviderId, kind: PackageKind, name: string): InstalledPackage | null {
  return state.packages[provider].find((pkg) => pkg.name === name && pkg.kind === kind) ?? null;
}

function findUpgrade(state: DemoState, provider: ProviderId, kind: PackageKind, name: string): PackageUpgrade | null {
  return state.upgrades.find((row) => row.provider === provider && row.kind === kind && row.name === name) ?? null;
}

function findInstaller(state: DemoState, id: string): CurlInstallerStatus | null {
  return state.installers.find((row) => row.id === id) ?? null;
}

function upgradeCommand(provider: ProviderId, pkg: InstalledPackage): PlannedCommandDto {
  const binary = providerBinary(provider);
  switch (provider) {
    case "homebrew":
      return command(
        [binary, "upgrade", brewFlag(pkg.kind), "--", pkg.name],
        `Actualizar ${pkg.name} con Homebrew`
      );
    case "npm":
      return command(
        [binary, "install", "--global", "--", `${pkg.name}@latest`],
        `Actualizar ${pkg.name} con npm`
      );
    case "pnpm":
      return command([binary, "update", "--global", "--", pkg.name], `Actualizar ${pkg.name} con pnpm`);
    case "bun":
      return command([binary, "update", "--global", "--", pkg.name], `Actualizar ${pkg.name} con bun`);
    case "cargo":
      return command(
        [binary, "install", "--locked", "--", pkg.name],
        `Actualizar ${pkg.name} con cargo`
      );
  }
}

function upgradeAllCommands(state: DemoState, provider: ProviderId | null): PlannedCommandDto[] {
  const providers: ProviderId[] = provider
    ? [provider]
    : ["homebrew", "npm", "pnpm", "bun", "cargo"];
  const commands: PlannedCommandDto[] = [];
  for (const id of providers) {
    // One command per package, sorted by name: a single failure does not abort
    // the rest, which is what the Rust engine plans too.
    const pending = state.upgrades
      .filter((row) => row.provider === id && !row.pinned)
      .slice()
      .sort((left, right) => byName(left.name, right.name));
    for (const row of pending) {
      const pkg = findPackage(state, row.provider, row.kind, row.name);
      if (pkg) commands.push(upgradeCommand(id, pkg));
    }
  }
  return commands;
}

function byName(left: string, right: string): number {
  const a = left.toLowerCase();
  const b = right.toLowerCase();
  if (a !== b) return a < b ? -1 : 1;
  if (left === right) return 0;
  return left < right ? -1 : 1;
}

function planFor(state: DemoState, action: ActionSpec): PlanResult {
  switch (action.kind) {
    case "upgrade": {
      if (!validPackageName(action.name)) {
        throw new Error("el nombre del paquete no es válido");
      }
      const pkg = findPackage(state, action.provider, action.pkg_kind, action.name);
      if (!pkg) throw new Error("el paquete no existe o el comando no coincide");
      const pending = findUpgrade(state, action.provider, action.pkg_kind, action.name);
      const warning = pending?.pinned
        ? `${pkg.name} está fijado: Homebrew no lo actualizará hasta que lo desfijes.`
        : pending
          ? null
          : "No hay una versión más nueva conocida para este paquete.";
      return {
        title: `Actualizar ${pkg.name}`,
        warning,
        commands: [upgradeCommand(action.provider, pkg)],
      };
    }
    case "uninstall": {
      if (!validPackageName(action.name)) {
        throw new Error("el nombre del paquete no es válido");
      }
      const pkg = findPackage(state, action.provider, action.pkg_kind, action.name);
      if (!pkg) throw new Error("el paquete no existe o el comando no coincide");
      let planned: PlannedCommandDto;
      switch (action.provider) {
        case "homebrew":
          planned = command(
            [BREW, "uninstall", brewFlag(pkg.kind), "--", pkg.name],
            `Desinstalar ${pkg.name} con Homebrew`
          );
          break;
        case "npm":
          planned = command([NPM, "uninstall", "--global", "--", pkg.name], `Desinstalar ${pkg.name} con npm`);
          break;
        case "pnpm":
          planned = command([PNPM, "remove", "--global", "--", pkg.name], `Desinstalar ${pkg.name} con pnpm`);
          break;
        case "bun":
          planned = command([BUN, "remove", "--global", "--", pkg.name], `Desinstalar ${pkg.name} con bun`);
          break;
        case "cargo":
          planned = command([CARGO, "uninstall", "--", pkg.name], `Desinstalar ${pkg.name} con cargo`);
          break;
      }
      return { title: `Desinstalar ${pkg.name}`, warning: null, commands: [planned] };
    }
    case "install": {
      if (!validPackageName(action.name)) {
        throw new Error("el nombre del paquete no es válido");
      }
      const binary = providerBinary(action.provider);
      let planned: PlannedCommandDto;
      switch (action.provider) {
        case "homebrew":
          planned = command(
            [binary, "install", brewFlag(action.pkg_kind), "--", action.name],
            `Instalar ${action.name} con Homebrew`
          );
          break;
        case "npm":
          planned = command(
            [binary, "install", "--global", "--", action.name],
            `Instalar ${action.name} con npm`
          );
          break;
        case "pnpm":
          planned = command([binary, "add", "--global", "--", action.name], `Instalar ${action.name} con pnpm`);
          break;
        case "bun":
          planned = command([binary, "add", "--global", "--", action.name], `Instalar ${action.name} con bun`);
          break;
        case "cargo":
          planned = command(
            [binary, "install", "--locked", "--", action.name],
            `Instalar ${action.name} con cargo`
          );
          break;
      }
      return { title: `Instalar ${action.name}`, warning: null, commands: [planned] };
    }
    case "upgrade_all": {
      const commands = upgradeAllCommands(state, action.provider);
      if (commands.length === 0) {
        throw new Error("no hay actualizaciones pendientes que aplicar");
      }
      const count = commands.length;
      return {
        title: `Actualizar todo (${count} ${count === 1 ? "paquete" : "paquetes"})`,
        warning: "Si un paquete falla, se continúa con el siguiente.",
        commands,
      };
    }
    case "upgrade_selected": {
      if (action.items.length === 0) {
        throw new Error("No se seleccionó ningún paquete para actualizar");
      }
      const seen = new Set<string>();
      const names: string[] = [];
      const commands: PlannedCommandDto[] = [];
      for (const item of action.items) {
        const provider = asProviderId(item.provider);
        if (!validPackageName(item.name)) {
          throw new Error(`el nombre del paquete no es válido: ${item.name}`);
        }
        const key = identity(provider, item.pkg_kind, item.name);
        if (seen.has(key)) continue;
        seen.add(key);
        const pkg = findPackage(state, provider, item.pkg_kind, item.name);
        if (!pkg) throw new Error(`el paquete ${item.name} no existe o el comando no coincide`);
        const pending = findUpgrade(state, provider, item.pkg_kind, item.name);
        if (!pending) throw new Error(`${item.name} no tiene una actualización pendiente`);
        names.push(item.name);
        commands.push(upgradeCommand(provider, pkg));
      }
      return {
        title:
          names.length === 1
            ? `Actualizar ${names[0]}`
            : `Actualizar ${names.length} paquetes seleccionados`,
        warning:
          commands.length > 1 ? "Si un paquete falla, se continúa con el siguiente." : null,
        commands,
      };
    }
    case "curl_install": {
      const entry = findInstaller(state, action.installer_id);
      if (!entry) throw new Error("el instalador no existe o el comando no coincide");
      return {
        title: `Instalar ${entry.name}`,
        warning: null,
        commands: [shellCommand(entry.command, `Ejecutar el instalador oficial de ${entry.name}`)],
      };
    }
    case "curl_uninstall": {
      const entry = findInstaller(state, action.installer_id);
      if (!entry) throw new Error("el instalador no existe o el comando no coincide");
      if (!entry.uninstall_command) {
        throw new Error(`${entry.name} no ofrece un desinstalador oficial`);
      }
      return {
        title: `Quitar ${entry.name}`,
        warning: null,
        commands: [
          shellCommand(
            entry.uninstall_command,
            `Quitar ${entry.name} con su desinstalador oficial`
          ),
        ],
      };
    }
  }
}

// ---------------------------------------------------------------------------
// Streaming helpers
// ---------------------------------------------------------------------------

interface Runner {
  readonly cancelled: boolean;
  sleep(ms: number): Promise<void>;
  cancel(): void;
}

function makeRunner(): Runner {
  let cancelled = false;
  let wake: (() => void) | null = null;
  const sleep = (ms: number): Promise<void> => {
    if (cancelled) return Promise.resolve();
    return new Promise<void>((resolve) => {
      const timer = setTimeout(() => {
        wake = null;
        resolve();
      }, ms);
      wake = () => {
        clearTimeout(timer);
        resolve();
      };
    });
  };
  return {
    get cancelled() {
      return cancelled;
    },
    sleep,
    cancel() {
      cancelled = true;
      const resume = wake;
      wake = null;
      if (resume) resume();
    },
  };
}

function progressFrame(label: string, fraction: number, finished: boolean): DownloadProgress {
  const percent = Math.round(fraction * 100);
  const totalKb = 2048;
  const movedKb = Math.max(0, Math.round(totalKb * fraction));
  const leftKb = Math.max(0, totalKb - movedKb);
  const filled = Math.round(20 * fraction);
  const bar = "#".repeat(filled) + "·".repeat(Math.max(0, 20 - filled));
  return {
    label,
    fraction,
    transferred_text: `${formatKb(movedKb)} / ${formatKb(totalKb)}`,
    remaining_text: leftKb > 0 ? `faltan ${formatKb(leftKb)}` : null,
    percent_text: `${percent}%`,
    cli_bar_line: `[${bar}] ${percent}% · ${label}`,
    is_finished: finished,
  };
}

function formatKb(kb: number): string {
  if (kb >= 1024) return `${(kb / 1024).toFixed(1)} MB`;
  return `${kb.toFixed(1)} KB`;
}

function applyAction(state: DemoState, action: ActionSpec): void {
  switch (action.kind) {
    case "upgrade": {
      const pending = findUpgrade(state, action.provider, action.pkg_kind, action.name);
      const pkg = findPackage(state, action.provider, action.pkg_kind, action.name);
      if (pending && pkg) {
        pkg.version = pending.available_version;
        state.upgrades = state.upgrades.filter((row) => row.id !== pending.id);
      }
      return;
    }
    case "uninstall": {
      const pkg = findPackage(state, action.provider, action.pkg_kind, action.name);
      if (!pkg) return;
      state.packages[action.provider] = state.packages[action.provider].filter(
        (row) => row.id !== pkg.id
      );
      state.upgrades = state.upgrades.filter((row) => row.id !== pkg.id);
      return;
    }
    case "install": {
      const known = state.remote[action.provider].find((row) => row.name === action.name);
      const binary = providerBinary(action.provider);
      const location =
        action.provider === "homebrew"
          ? `/opt/homebrew/Cellar/${action.name}/latest`
          : action.provider === "cargo"
            ? `~/.cargo/bin/${action.name}`
            : `/opt/homebrew/lib/node_modules/${action.name}`;
      state.packages[action.provider] = [
        ...state.packages[action.provider],
        installed(
          action.provider,
          action.pkg_kind,
          action.name,
          known?.version ?? "latest",
          known?.summary ?? `Instalado con ${binary}`,
          location
        ),
      ];
      return;
    }
    case "upgrade_all": {
      const providers: ProviderId[] = action.provider
        ? [action.provider]
        : ["homebrew", "npm", "pnpm", "bun", "cargo"];
      for (const provider of providers) {
        for (const pending of state.upgrades.filter((row) => row.provider === provider && !row.pinned)) {
          const pkg = findPackage(state, pending.provider, pending.kind, pending.name);
          if (pkg) pkg.version = pending.available_version;
        }
        state.upgrades = state.upgrades.filter(
          (row) => !(row.provider === provider && !row.pinned)
        );
      }
      return;
    }
    case "upgrade_selected": {
      for (const item of action.items) {
        const provider = asProviderId(item.provider);
        const pending = findUpgrade(state, provider, item.pkg_kind, item.name);
        const pkg = findPackage(state, provider, item.pkg_kind, item.name);
        if (pending && pkg) {
          pkg.version = pending.available_version;
          state.upgrades = state.upgrades.filter((row) => row.id !== pending.id);
        }
      }
      return;
    }
    case "curl_install": {
      const entry = findInstaller(state, action.installer_id);
      if (!entry) return;
      entry.installed = true;
      entry.path = entry.path ?? `~/.local/bin/${entry.id}`;
      entry.version = entry.version ?? "latest";
      return;
    }
    case "curl_uninstall": {
      const entry = findInstaller(state, action.installer_id);
      if (!entry) return;
      entry.installed = false;
      entry.path = null;
      entry.version = null;
      return;
    }
  }
}

function cloneState(state: DemoState): DemoState {
  return {
    packages: {
      homebrew: state.packages.homebrew.map((pkg) => ({ ...pkg })),
      npm: state.packages.npm.map((pkg) => ({ ...pkg })),
      pnpm: state.packages.pnpm.map((pkg) => ({ ...pkg })),
      bun: state.packages.bun.map((pkg) => ({ ...pkg })),
      cargo: state.packages.cargo.map((pkg) => ({ ...pkg })),
    },
    upgrades: state.upgrades.map((row) => ({ ...row })),
    installers: state.installers.map((row) => ({ ...row })),
    details: state.details,
    remote: state.remote,
    snapshots: state.snapshots,
  };
}

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

class DemoClient implements BackendClient {
  private state: DemoState = createState();
  private runners = new Set<Runner>();
  private closed = false;

  scan(onEvent: (event: EngineEvent) => void): { cancel(): void; done: Promise<void> } {
    const runner = this.track(makeRunner());
    const emit = (event: EngineEvent) => {
      if (!this.closed) onEvent(event);
    };
    const done = (async () => {
      const providers: ProviderId[] = ["homebrew", "npm", "pnpm", "bun", "cargo"];
      for (const provider of providers) {
        if (runner.cancelled) break;
        emit({ event: "scan_progress", stage: "providers", current: provider });
        await runner.sleep(70);
        if (runner.cancelled) break;
        const snapshot = {
          ...this.state.snapshots[provider],
          package_count: this.state.packages[provider].length,
        };
        this.state.snapshots[provider] = snapshot;
        emit({ event: "provider_snapshot", snapshot });
        await runner.sleep(70);
        if (runner.cancelled) break;
        emit({ event: "packages", provider, items: this.state.packages[provider].map((pkg) => ({ ...pkg })) });
        await runner.sleep(30);
      }
      if (!runner.cancelled) {
        emit({ event: "scan_progress", stage: "installers", current: null });
        await runner.sleep(90);
      }
      if (!runner.cancelled) {
        emit({ event: "installers", items: this.state.installers.map((row) => ({ ...row })) });
        await runner.sleep(40);
      }
      if (!runner.cancelled) {
        emit({ event: "scan_progress", stage: "upgrades", current: null });
        await runner.sleep(90);
      }
      if (!runner.cancelled) {
        emit({ event: "upgrades", items: this.state.upgrades.map((row) => ({ ...row })) });
        await runner.sleep(40);
      }
      this.runners.delete(runner);
      emit({ event: "scan_done", cancelled: runner.cancelled });
    })();
    return { cancel: () => runner.cancel(), done };
  }

  async details(pkg: InstalledPackage): Promise<PackageDetails> {
    await new Promise((resolve) => setTimeout(resolve, 70));
    const known = this.state.details[pkg.name];
    const pending = findUpgrade(this.state, pkg.provider, pkg.kind, pkg.name);
    const homepage =
      known?.homepage ??
      (pkg.provider === "homebrew"
        ? pkg.kind === "cask"
          ? `https://formulae.brew.sh/cask/${pkg.name}`
          : `https://formulae.brew.sh/formula/${pkg.name}`
        : pkg.provider === "cargo"
          ? `https://crates.io/crates/${pkg.name}`
          : `https://www.npmjs.com/package/${pkg.name}`);
    return {
      summary: pkg.summary,
      homepage,
      location: pkg.location,
      dependencies: known?.dependencies ?? [],
      pinned: pending?.pinned ?? false,
    };
  }

  async search(provider: ProviderId, query: string): Promise<RemotePackage[]> {
    const text = query.trim();
    if (text.length < 1 || text.length > 80) {
      throw new Error("la búsqueda tiene que tener entre 1 y 80 caracteres");
    }
    if (/[\u0000-\u001f\u007f]/.test(text)) {
      throw new Error("la búsqueda tiene caracteres no válidos");
    }
    await new Promise((resolve) => setTimeout(resolve, 90));
    const lower = text.toLowerCase();
    return this.state.remote[provider]
      .filter((row) => row.name.toLowerCase().includes(lower) || row.summary.toLowerCase().includes(lower))
      .map((row) => ({ ...row }))
      .slice(0, 12);
  }

  async plan(action: ActionSpec): Promise<PlanResult> {
    await new Promise((resolve) => setTimeout(resolve, 60));
    return planFor(this.state, action);
  }

  execute(
    action: ActionSpec,
    expectedCommands: string[],
    dryRun: boolean,
    onEvent: (event: EngineEvent) => void
  ): { cancel(): void; done: Promise<{ succeeded: boolean; cancelled: boolean; summary: string }> } {
    const runner = this.track(makeRunner());
    const emit = (event: EngineEvent) => {
      if (!this.closed) onEvent(event);
    };

    const done = (async () => {
      let plan: PlanResult;
      try {
        plan = planFor(this.state, action);
      } catch (error) {
        const message = error instanceof Error ? error.message : String(error);
        emit({ event: "error", message });
        return { succeeded: false, cancelled: false, summary: message };
      }

      const displays = plan.commands.map((entry) => entry.display);
      const matches =
        displays.length > 0 &&
        displays.length === expectedCommands.length &&
        displays.every((display, index) => display === expectedCommands[index]);
      if (!matches) {
        const message =
          displays.length === 0
            ? "el plan está vacío: no hay ningún comando que ejecutar"
            : "el paquete no existe o el comando no coincide";
        emit({ event: "error", message });
        return { succeeded: false, cancelled: false, summary: message };
      }

      const total = plan.commands.length;
      for (let index = 0; index < total; index += 1) {
        if (runner.cancelled) break;
        const entry = plan.commands[index];
        emit({
          event: "op_started",
          index,
          total,
          display: entry.display,
          summary: entry.summary,
        });
        await runner.sleep(dryRun ? 60 : 140);
        if (dryRun) {
          emit({ event: "op_stdout", text: `dry-run: would run ${entry.display}` });
          await runner.sleep(40);
        } else if (!runner.cancelled) {
          emit({ event: "op_stdout", text: `==> ${entry.summary}` });
          const label = planLabel(action, entry);
          const steps = 8;
          for (let step = 0; step <= steps; step += 1) {
            if (runner.cancelled) break;
            emit({
              event: "op_progress",
              progress: progressFrame(label, step / steps, step === steps),
            });
            if (step < steps) await runner.sleep(70);
          }
          if (!runner.cancelled) {
            emit({
              event: "op_stderr",
              text: `==> ${label}: listo`,
              is_error: false,
            });
          }
        }
        const cancelled = runner.cancelled;
        emit({
          event: "op_step_done",
          index,
          exit_code: cancelled ? 130 : 0,
          succeeded: !cancelled,
          failure: cancelled ? "cancelado" : null,
        });
        if (cancelled) break;
      }

      if (runner.cancelled) {
        this.runners.delete(runner);
        emit({ event: "op_finished", succeeded: false, cancelled: true, summary: "cancelado" });
        return { succeeded: false, cancelled: true, summary: "cancelado" };
      }

      if (!dryRun) applyAction(this.state, action);
      const summary = `${total}/${total} completados`;
      this.runners.delete(runner);
      emit({ event: "op_finished", succeeded: true, cancelled: false, summary });
      return { succeeded: true, cancelled: false, summary };
    })();

    return { cancel: () => runner.cancel(), done };
  }

  close(): void {
    this.closed = true;
    for (const runner of this.runners) runner.cancel();
    this.runners.clear();
  }

  private track(runner: Runner): Runner {
    this.runners.add(runner);
    return runner;
  }
}

function planLabel(action: ActionSpec, entry: PlannedCommandDto): string {
  switch (action.kind) {
    case "upgrade":
    case "uninstall":
    case "install":
      return action.name;
    case "curl_install":
    case "curl_uninstall":
      return action.installer_id;
    case "upgrade_all":
    case "upgrade_selected":
      return entry.summary;
  }
}

/** The version string shown in `--demo`'s header. */
export const DEMO_ENGINE_VERSION = DEMO_VERSION;

/** Creates the standalone demo backend. Touches nothing on this machine. */
export function createDemoClient(): BackendClient {
  return new DemoClient();
}

/** A copy of the demo catalog, handy for tests and previews. */
export function demoCatalog(): {
  packages: Record<ProviderId, InstalledPackage[]>;
  upgrades: PackageUpgrade[];
  installers: CurlInstallerStatus[];
} {
  const state = cloneState(createState());
  return { packages: state.packages, upgrades: state.upgrades, installers: state.installers };
}
