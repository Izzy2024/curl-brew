/**
 * The `--demo` backend: a realistic made-up catalog, on macOS or on Linux.
 *
 * Standalone by design — no Rust binary, no network, no reads and no writes on
 * this machine. It implements the same {@link BackendClient} contract as the
 * NDJSON engine client, including the server-side guarantees the UI relies on:
 * `execute` re-plans the semantic action and refuses to run when
 * `expected_commands` does not match the plan verbatim.
 *
 * Two catalogs exist: `darwin` (Homebrew plus the language managers) and
 * `linux` (apt, Flatpak, npm and cargo), so `--demo` shows the platform it runs
 * on and `--demo-linux` previews a Linux machine from anywhere.
 */

import { PROVIDER_IDS } from "./categories";
import {
  SUDO_AUTH_FAILED_ERROR,
  SUDO_AUTH_REQUIRED_ERROR,
  planNeedsSudo,
  type ActionSpec,
  type BackendClient,
  type CurlInstallerStatus,
  type DownloadProgress,
  type EngineEvent,
  type InstalledPackage,
  type PackageDetails,
  type PackageKind,
  type PackageUpgrade,
  type PlanResult,
  type PlannedCommandDto,
  type ProviderId,
  type ProviderSnapshot,
  type RemotePackage,
} from "./types";

/** Which made-up machine the demo simulates. */
export type DemoPlatform = "darwin" | "linux";

/** Optional demo configuration; the platform defaults to the running one. */
export interface DemoOptions {
  platform?: DemoPlatform;
  /** When true, elevated `sudo -n` plans require a password on the first run (`"wrong"` fails). */
  requireSudoAuth?: boolean;
}

const BREW = "/opt/homebrew/bin/brew";
const NPM = "/opt/homebrew/bin/npm";
const LINUX_NPM = "/usr/bin/npm";
const APT = "/usr/bin/apt";
const FLATPAK = "/usr/bin/flatpak";
const PNPM = "~/.local/share/pnpm/pnpm";
const BUN = "~/.bun/bin/bun";
const CARGO = "~/.cargo/bin/cargo";
const ZSH = "/bin/zsh";
const BASH = "/bin/bash";

const DEMO_VERSION = "1.0.3";

const HOMEBREW_MODULES = "/opt/homebrew/lib/node_modules";
const LINUX_MODULES = "/usr/local/lib/node_modules";

/** The platform `--demo` simulates when no option says otherwise. */
export function defaultDemoPlatform(): DemoPlatform {
  return process.platform === "linux" ? "linux" : "darwin";
}

// ---------------------------------------------------------------------------
// Catalog
// ---------------------------------------------------------------------------

interface DemoState {
  platform: DemoPlatform;
  /** Managers this made-up machine has, in canonical order. */
  providers: ProviderId[];
  /** Absolute path (or `~` path) of each present manager's binary. */
  binaries: Partial<Record<ProviderId, string>>;
  /** Shell the curl installers are wrapped in. */
  shell: string;
  snapshots: Partial<Record<ProviderId, ProviderSnapshot>>;
  packages: Partial<Record<ProviderId, InstalledPackage[]>>;
  upgrades: PackageUpgrade[];
  installers: CurlInstallerStatus[];
  details: Record<string, { homepage: string; dependencies: string[] }>;
  remote: Partial<Record<ProviderId, RemotePackage[]>>;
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

function aptPackages(): InstalledPackage[] {
  const system = (name: string, version: string, summary: string, binary?: string): InstalledPackage =>
    installed("apt", "systemPackage", name, version, summary, `/usr/bin/${binary ?? name}`);
  return [
    system("curl", "8.5.0", "Cliente de transferencia de datos con soporte HTTP/2 y HTTP/3"),
    system("git", "2.43.0", "Sistema de control de versiones distribuido"),
    system("htop", "3.3.0", "Visor de procesos interactivo"),
    system("vim", "9.1.0016", "Editor de texto modal"),
    system("python3", "3.12.3", "Intérprete interactivo orientado a objetos"),
    system("openssl", "3.0.13", "Kit de criptografía y TLS/SSL"),
    system("wget", "1.21.4", "Recuperador de archivos de Internet"),
    system("tmux", "3.4", "Multiplexor de terminal"),
    system("zsh", "5.9", "Shell Z con funciones avanzadas", "zsh"),
    system("ripgrep", "14.1.0", "Buscador de texto recursivo consciente de .gitignore", "rg"),
    system("build-essential", "12.10", "Compiladores y cabeceras de desarrollo de Debian"),
    system("ca-certificates", "20240203", "Certificados de autoridades raíz de confianza"),
  ];
}

function flatpakPackages(): InstalledPackage[] {
  const app = (name: string, version: string, summary: string, folder: string): InstalledPackage =>
    installed(
      "flatpak",
      "flatpak",
      name,
      version,
      summary,
      `~/.local/share/flatpak/app/${folder}`
    );
  return [
    app("org.mozilla.firefox", "128.5.0", "Navegador web de Mozilla", "org.mozilla.firefox"),
    app("com.visualstudio.code", "1.95.3", "Editor de código de Microsoft", "com.visualstudio.code"),
    app("org.gnome.Calculator", "46.0", "Calculadora de GNOME", "org.gnome.Calculator"),
  ];
}

function npmPackages(modules: string = HOMEBREW_MODULES): InstalledPackage[] {
  const global = (name: string, version: string, summary: string, folder?: string): InstalledPackage =>
    installed(
      "npm",
      "globalPackage",
      name,
      version,
      summary,
      `${modules}/${folder ?? name}`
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

function snapshot(
  id: ProviderId,
  name: string,
  version: string,
  binary: string,
  packages: Partial<Record<ProviderId, InstalledPackage[]>>
): ProviderSnapshot {
  return {
    id,
    name,
    status: "available",
    version,
    binary,
    expected_binary: null,
    error: null,
    package_count: packages[id]?.length ?? 0,
    load_error: null,
  };
}

function buildSnapshots(state: Pick<DemoState, "packages" | "binaries">): Partial<Record<ProviderId, ProviderSnapshot>> {
  const known: Partial<Record<ProviderId, [string, string]>> = {
    apt: ["APT", "apt 2.7.14 (amd64)"],
    flatpak: ["Flatpak", "Flatpak 1.14.10"],
    homebrew: ["Homebrew", "Homebrew 4.4.2"],
    npm: ["npm", "10.9.0"],
    pnpm: ["pnpm", "9.14.2"],
    bun: ["bun", "1.1.38"],
    cargo: ["cargo", "1.85.0"],
  };
  const snapshots: Partial<Record<ProviderId, ProviderSnapshot>> = {};
  for (const id of PROVIDER_IDS) {
    const binary = state.binaries[id];
    const entry = known[id];
    if (!binary || !entry) continue;
    snapshots[id] = snapshot(id, entry[0], entry[1], binary, state.packages);
  }
  return snapshots;
}

function demoInstallers(platform: DemoPlatform = "darwin"): CurlInstallerStatus[] {
  const mac = platform === "darwin";
  return [
    installer(
      "homebrew",
      "Homebrew",
      "Gestor de paquetes del sistema en macOS y Linux.",
      '/bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"',
      "https://brew.sh",
      mac
        ? { installed: true, path: "/opt/homebrew/bin/brew", version: "4.4.2" }
        : { installed: false }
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
      mac
        ? { installed: true, path: "/Applications/magpie.app/Contents/MacOS/magpie", version: "0.9.1" }
        : { installed: false },
      "curl -fsSL https://usemagpie.ai/install.sh | sh -s -- --uninstall"
    ),
  ];
}

function demoRemote(): Partial<Record<ProviderId, RemotePackage[]>> {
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

function linuxRemote(): Partial<Record<ProviderId, RemotePackage[]>> {
  const system = (name: string, version: string, summary: string) =>
    remote("apt", "systemPackage", name, version, summary);
  const app = (name: string, version: string, summary: string) =>
    remote("flatpak", "flatpak", name, version, summary);
  return {
    apt: [
      system("htop", "3.3.0", "Visor de procesos interactivo"),
      system("tmux", "3.4", "Multiplexor de terminal"),
      system("ripgrep", "14.1.1", "Buscador de texto recursivo consciente de .gitignore"),
      system("neofetch", "7.1.0", "Información del sistema en la terminal"),
      system("zsh", "5.9", "Shell Z con funciones avanzadas"),
      system("jq", "1.7.1", "Procesador JSON de línea de comandos"),
    ],
    flatpak: [
      app("org.videolan.VLC", "3.0.21", "Reproductor multimedia"),
      app("org.gimp.GIMP", "2.10.38", "Editor de imágenes"),
      app("com.spotify.Client", "1.2.45", "Servicio de música en streaming"),
      app("org.gnome.Builder", "46.2", "IDE de GNOME"),
    ],
    npm: demoRemote().npm,
    cargo: demoRemote().cargo,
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

function linuxDetails(): Record<string, { homepage: string; dependencies: string[] }> {
  return {
    ...demoDetails(),
    curl: { homepage: "https://curl.se", dependencies: ["libcurl4", "libssl3"] },
    git: { homepage: "https://git-scm.com", dependencies: ["libc6", "zlib1g"] },
    python3: { homepage: "https://www.python.org", dependencies: ["libpython3.12-stdlib"] },
    "org.mozilla.firefox": {
      homepage: "https://www.mozilla.org/firefox/",
      dependencies: ["org.freedesktop.Platform"],
    },
    "com.visualstudio.code": { homepage: "https://code.visualstudio.com", dependencies: [] },
  };
}

function darwinState(): DemoState {
  const packages: Partial<Record<ProviderId, InstalledPackage[]>> = {
    homebrew: homebrewPackages(),
    npm: npmPackages(HOMEBREW_MODULES),
    pnpm: pnpmPackages(),
    bun: bunPackages(),
    cargo: cargoPackages(),
  };
  const binaries: Partial<Record<ProviderId, string>> = {
    homebrew: BREW,
    npm: NPM,
    pnpm: PNPM,
    bun: BUN,
    cargo: CARGO,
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
    platform: "darwin",
    providers: ["homebrew", "npm", "pnpm", "bun", "cargo"],
    binaries,
    shell: ZSH,
    packages,
    upgrades,
    installers: demoInstallers("darwin"),
    details: demoDetails(),
    remote: demoRemote(),
    snapshots: buildSnapshots({ packages, binaries }),
  };
}

function linuxState(): DemoState {
  const packages: Partial<Record<ProviderId, InstalledPackage[]>> = {
    apt: aptPackages(),
    flatpak: flatpakPackages(),
    npm: npmPackages(LINUX_MODULES),
    cargo: cargoPackages(),
  };
  const binaries: Partial<Record<ProviderId, string>> = {
    apt: APT,
    flatpak: FLATPAK,
    npm: LINUX_NPM,
    cargo: CARGO,
  };
  const upgrades: PackageUpgrade[] = [
    upgrade("apt", "systemPackage", "curl", "8.5.0", "8.9.1"),
    upgrade("apt", "systemPackage", "git", "2.43.0", "2.45.2"),
    upgrade("flatpak", "flatpak", "org.mozilla.firefox", "128.5.0", "133.0"),
    upgrade("flatpak", "flatpak", "com.visualstudio.code", "1.95.3", "1.96.0"),
    upgrade("npm", "globalPackage", "typescript", "5.7.2", "5.7.3"),
  ];
  return {
    platform: "linux",
    providers: ["apt", "flatpak", "npm", "cargo"],
    binaries,
    shell: BASH,
    packages,
    upgrades,
    installers: demoInstallers("linux"),
    details: linuxDetails(),
    remote: linuxRemote(),
    snapshots: buildSnapshots({ packages, binaries }),
  };
}

function createState(platform: DemoPlatform): DemoState {
  return platform === "linux" ? linuxState() : darwinState();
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
    case "apt":
    case "dnf":
    case "pacman":
    case "flatpak":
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

function binaryFor(state: DemoState, provider: ProviderId): string {
  const binary = state.binaries[provider];
  if (!binary) throw new Error(`gestor no disponible en esta máquina: ${provider}`);
  return binary;
}

function brewFlag(kind: PackageKind): string {
  return kind === "cask" ? "--cask" : "--formula";
}

function shellCommand(state: DemoState, line: string, summary: string): PlannedCommandDto {
  return command([state.shell, "-lc", line], summary);
}

function findPackage(
  state: DemoState,
  provider: ProviderId,
  kind: PackageKind,
  name: string
): InstalledPackage | null {
  return (state.packages[provider] ?? []).find((pkg) => pkg.name === name && pkg.kind === kind) ?? null;
}

function findUpgrade(
  state: DemoState,
  provider: ProviderId,
  kind: PackageKind,
  name: string
): PackageUpgrade | null {
  return state.upgrades.find((row) => row.provider === provider && row.kind === kind && row.name === name) ?? null;
}

function findInstaller(state: DemoState, id: string): CurlInstallerStatus | null {
  return state.installers.find((row) => row.id === id) ?? null;
}

function upgradeCommand(state: DemoState, provider: ProviderId, pkg: InstalledPackage): PlannedCommandDto {
  const binary = binaryFor(state, provider);
  switch (provider) {
    case "homebrew":
      return command(
        [binary, "upgrade", brewFlag(pkg.kind), "--", pkg.name],
        `Actualizar ${pkg.name} con Homebrew`
      );
    case "apt":
      return command(
        ["sudo", "-n", "apt", "install", "-y", "--only-upgrade", "--", pkg.name],
        `Actualizar ${pkg.name} con apt`
      );
    case "dnf":
      return command(
        ["sudo", "-n", "dnf", "upgrade", "-y", "--", pkg.name],
        `Actualizar ${pkg.name} con dnf`
      );
    case "pacman":
      return command(
        ["sudo", "-n", "pacman", "-S", "--noconfirm", "--", pkg.name],
        `Actualizar ${pkg.name} con pacman`
      );
    case "flatpak":
      return command([binary, "update", "-y", pkg.name], `Actualizar ${pkg.name} con Flatpak`);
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

/**
 * Managers whose whole inventory is updated by one command, so "update all"
 * stays one confirmed command instead of one per package.
 */
function upgradeAllCommand(state: DemoState, provider: ProviderId): PlannedCommandDto | null {
  switch (provider) {
    case "apt":
      return command(["sudo", "-n", "apt", "upgrade", "-y"], "Actualizar el sistema con apt");
    case "dnf":
      return command(["sudo", "-n", "dnf", "upgrade", "-y"], "Actualizar el sistema con dnf");
    case "pacman":
      return command(
        ["sudo", "-n", "pacman", "-Syu", "--noconfirm"],
        "Actualizar el sistema con pacman"
      );
    case "flatpak":
      return command([binaryFor(state, "flatpak"), "update", "-y"], "Actualizar las apps Flatpak");
    default:
      return null;
  }
}

function upgradeAllCommands(state: DemoState, provider: ProviderId | null): PlannedCommandDto[] {
  const providers: ProviderId[] = provider ? [provider] : state.providers;
  const commands: PlannedCommandDto[] = [];
  for (const id of providers) {
    const pending = state.upgrades
      .filter((row) => row.provider === id && !row.pinned)
      .slice()
      .sort((left, right) => byName(left.name, right.name));
    if (pending.length === 0) continue;
    const batch = upgradeAllCommand(state, id);
    if (batch) {
      commands.push(batch);
      continue;
    }
    // One command per package, sorted by name: a single failure does not abort
    // the rest, which is what the Rust engine plans too.
    for (const row of pending) {
      const pkg = findPackage(state, row.provider, row.kind, row.name);
      if (pkg) commands.push(upgradeCommand(state, id, pkg));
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

function uninstallCommand(state: DemoState, provider: ProviderId, pkg: InstalledPackage): PlannedCommandDto {
  const binary = binaryFor(state, provider);
  switch (provider) {
    case "homebrew":
      return command(
        [binary, "uninstall", brewFlag(pkg.kind), "--", pkg.name],
        `Desinstalar ${pkg.name} con Homebrew`
      );
    case "apt":
      return command(
        ["sudo", "-n", "apt", "remove", "-y", "--", pkg.name],
        `Desinstalar ${pkg.name} con apt`
      );
    case "dnf":
      return command(
        ["sudo", "-n", "dnf", "remove", "-y", "--", pkg.name],
        `Desinstalar ${pkg.name} con dnf`
      );
    case "pacman":
      return command(
        ["sudo", "-n", "pacman", "-R", "--noconfirm", "--", pkg.name],
        `Desinstalar ${pkg.name} con pacman`
      );
    case "flatpak":
      return command([binary, "uninstall", "-y", pkg.name], `Desinstalar ${pkg.name} con Flatpak`);
    case "npm":
      return command([binary, "uninstall", "--global", "--", pkg.name], `Desinstalar ${pkg.name} con npm`);
    case "pnpm":
      return command([binary, "remove", "--global", "--", pkg.name], `Desinstalar ${pkg.name} con pnpm`);
    case "bun":
      return command([binary, "remove", "--global", "--", pkg.name], `Desinstalar ${pkg.name} con bun`);
    case "cargo":
      return command([binary, "uninstall", "--", pkg.name], `Desinstalar ${pkg.name} con cargo`);
  }
}

function installCommand(
  state: DemoState,
  provider: ProviderId,
  kind: PackageKind,
  name: string
): PlannedCommandDto {
  const binary = binaryFor(state, provider);
  switch (provider) {
    case "homebrew":
      return command(
        [binary, "install", brewFlag(kind), "--", name],
        `Instalar ${name} con Homebrew`
      );
    case "apt":
      return command(["sudo", "-n", "apt", "install", "-y", "--", name], `Instalar ${name} con apt`);
    case "dnf":
      return command(["sudo", "-n", "dnf", "install", "-y", "--", name], `Instalar ${name} con dnf`);
    case "pacman":
      return command(
        ["sudo", "-n", "pacman", "-S", "--noconfirm", "--", name],
        `Instalar ${name} con pacman`
      );
    case "flatpak":
      return command(
        [binary, "install", "--user", "-y", "flathub", name],
        `Instalar ${name} con Flatpak`
      );
    case "npm":
      return command([binary, "install", "--global", "--", name], `Instalar ${name} con npm`);
    case "pnpm":
      return command([binary, "add", "--global", "--", name], `Instalar ${name} con pnpm`);
    case "bun":
      return command([binary, "add", "--global", "--", name], `Instalar ${name} con bun`);
    case "cargo":
      return command([binary, "install", "--locked", "--", name], `Instalar ${name} con cargo`);
  }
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
        commands: [upgradeCommand(state, action.provider, pkg)],
      };
    }
    case "uninstall": {
      if (!validPackageName(action.name)) {
        throw new Error("el nombre del paquete no es válido");
      }
      const pkg = findPackage(state, action.provider, action.pkg_kind, action.name);
      if (!pkg) throw new Error("el paquete no existe o el comando no coincide");
      return { title: `Desinstalar ${pkg.name}`, warning: null, commands: [uninstallCommand(state, action.provider, pkg)] };
    }
    case "install": {
      if (!validPackageName(action.name)) {
        throw new Error("el nombre del paquete no es válido");
      }
      return {
        title: `Instalar ${action.name}`,
        warning: null,
        commands: [installCommand(state, action.provider, action.pkg_kind, action.name)],
      };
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
        commands.push(upgradeCommand(state, provider, pkg));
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
        commands: [shellCommand(state, entry.command, `Ejecutar el instalador oficial de ${entry.name}`)],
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
            state,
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

/** Where a freshly installed package would land, for the demo's detail line. */
function installLocation(state: DemoState, provider: ProviderId, name: string): string {
  switch (provider) {
    case "homebrew":
      return `/opt/homebrew/Cellar/${name}/latest`;
    case "apt":
      return `/usr/bin/${name}`;
    case "flatpak":
      return `~/.local/share/flatpak/app/${name}`;
    case "cargo":
      return `~/.cargo/bin/${name}`;
    default:
      return state.platform === "darwin"
        ? `${HOMEBREW_MODULES}/${name}`
        : `${LINUX_MODULES}/${name}`;
  }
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
      state.packages[action.provider] = (state.packages[action.provider] ?? []).filter(
        (row) => row.id !== pkg.id
      );
      state.upgrades = state.upgrades.filter((row) => row.id !== pkg.id);
      return;
    }
    case "install": {
      const known = (state.remote[action.provider] ?? []).find((row) => row.name === action.name);
      const list = state.packages[action.provider] ?? [];
      state.packages[action.provider] = [
        ...list,
        installed(
          action.provider,
          action.pkg_kind,
          action.name,
          known?.version ?? "latest",
          known?.summary ?? `Instalado con ${binaryFor(state, action.provider)}`,
          installLocation(state, action.provider, action.name)
        ),
      ];
      return;
    }
    case "upgrade_all": {
      const providers: ProviderId[] = action.provider ? [action.provider] : state.providers;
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

function clonePackages(
  packages: Partial<Record<ProviderId, InstalledPackage[]>>
): Partial<Record<ProviderId, InstalledPackage[]>> {
  const copy: Partial<Record<ProviderId, InstalledPackage[]>> = {};
  for (const [id, list] of Object.entries(packages)) {
    if (!list) continue;
    copy[id as ProviderId] = list.map((pkg) => ({ ...pkg }));
  }
  return copy;
}

function cloneState(state: DemoState): DemoState {
  return {
    platform: state.platform,
    providers: [...state.providers],
    binaries: { ...state.binaries },
    shell: state.shell,
    packages: clonePackages(state.packages),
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
  private state: DemoState;
  private readonly requireSudoAuth: boolean;
  private sudoAuthenticated = false;
  private runners = new Set<Runner>();
  private closed = false;

  constructor(options: DemoOptions = {}) {
    this.state = createState(options.platform ?? defaultDemoPlatform());
    this.requireSudoAuth = Boolean(options.requireSudoAuth);
  }

  scan(onEvent: (event: EngineEvent) => void): { cancel(): void; done: Promise<void> } {
    const runner = this.track(makeRunner());
    const emit = (event: EngineEvent) => {
      if (!this.closed) onEvent(event);
    };
    const done = (async () => {
      // The engine announces which managers this machine has before scanning, so
      // the sidebar can be exact from the first frame.
      const providers: ProviderId[] = [...this.state.providers];
      emit({ event: "hello", version: DEMO_VERSION, providers });
      for (const provider of providers) {
        if (runner.cancelled) break;
        emit({ event: "scan_progress", stage: "providers", current: provider });
        await runner.sleep(70);
        if (runner.cancelled) break;
        const previous = this.state.snapshots[provider];
        if (!previous) continue;
        const snapshot = {
          ...previous,
          package_count: (this.state.packages[provider] ?? []).length,
        };
        this.state.snapshots[provider] = snapshot;
        emit({ event: "provider_snapshot", snapshot });
        await runner.sleep(70);
        if (runner.cancelled) break;
        emit({
          event: "packages",
          provider,
          items: (this.state.packages[provider] ?? []).map((pkg) => ({ ...pkg })),
        });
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
    return {
      summary: pkg.summary,
      homepage: known?.homepage ?? defaultHomepage(pkg),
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
    return (this.state.remote[provider] ?? [])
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
    onEvent: (event: EngineEvent) => void,
    sudoPassword?: string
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

      if (this.requireSudoAuth && !dryRun && planNeedsSudo(plan) && !this.sudoAuthenticated) {
        if (!sudoPassword) {
          this.runners.delete(runner);
          emit({ event: "error", message: SUDO_AUTH_REQUIRED_ERROR });
          return { succeeded: false, cancelled: false, summary: SUDO_AUTH_REQUIRED_ERROR };
        }
        if (sudoPassword === "wrong") {
          this.runners.delete(runner);
          emit({ event: "error", message: SUDO_AUTH_FAILED_ERROR });
          return { succeeded: false, cancelled: false, summary: SUDO_AUTH_FAILED_ERROR };
        }
        this.sudoAuthenticated = true;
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

/** Official-ish homepage a demo package would link to. */
function defaultHomepage(pkg: InstalledPackage): string {
  switch (pkg.provider) {
    case "homebrew":
      return pkg.kind === "cask"
        ? `https://formulae.brew.sh/cask/${pkg.name}`
        : `https://formulae.brew.sh/formula/${pkg.name}`;
    case "apt":
      return `https://packages.debian.org/${pkg.name}`;
    case "dnf":
      return `https://packages.fedoraproject.org/pkgs/${pkg.name}`;
    case "pacman":
      return `https://archlinux.org/packages/?q=${pkg.name}`;
    case "flatpak":
      return `https://flathub.org/apps/${pkg.name}`;
    case "cargo":
      return `https://crates.io/crates/${pkg.name}`;
    default:
      return `https://www.npmjs.com/package/${pkg.name}`;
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

/**
 * Creates the standalone demo backend. Touches nothing on this machine.
 *
 * Without `options.platform` it simulates the machine it runs on, so Linux users
 * see apt and Flatpak instead of Homebrew.
 */
export function createDemoClient(options: DemoOptions = {}): BackendClient {
  return new DemoClient(options);
}

/** A copy of the demo catalog, handy for tests and previews. */
export function demoCatalog(options: DemoOptions = {}): {
  platform: DemoPlatform;
  providers: ProviderId[];
  packages: Partial<Record<ProviderId, InstalledPackage[]>>;
  upgrades: PackageUpgrade[];
  installers: CurlInstallerStatus[];
} {
  const state = cloneState(createState(options.platform ?? defaultDemoPlatform()));
  return {
    platform: state.platform,
    providers: state.providers,
    packages: state.packages,
    upgrades: state.upgrades,
    installers: state.installers,
  };
}
