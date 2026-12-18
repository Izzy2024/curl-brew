//! Catálogo de paquetes e instaladores de demostración.
//!
//! Datos realistas de Homebrew, npm, pnpm, bun y cargo, y el catálogo de instaladores por `curl` con
//! Magpie ya instalado. Son constantes de la demo: no representan esta máquina.

use curlbrew_core::{PackageKind, ProviderId};
use curlbrew_providers::{CurlInstaller, CurlInstallerStatus, CurlPresence};

use super::{DemoProvider, Style, entry};

pub(super) fn homebrew() -> DemoProvider {
    use PackageKind::{Cask, Formula};
    DemoProvider {
        id: ProviderId::homebrew(),
        name: "Homebrew",
        version: "4.6.1",
        binary: "brew",
        style: Style::Brew,
        installed: true,
        entries: vec![
            entry("btop", "1.4.0", Formula, "Monitor de recursos con gráficos")
                .homepage("https://github.com/aristocratos/btop")
                .location("/opt/homebrew/Cellar/btop/1.4.0")
                .deps(&["gcc"])
                .upgrading_to("1.4.3"),
            entry("curl", "8.12.1", Formula, "Cliente HTTP por línea de comandos")
                .homepage("https://curl.se")
                .location("/opt/homebrew/Cellar/curl/8.12.1")
                .deps(&["openssl@3", "libnghttp3"]),
            entry("ffmpeg", "7.1.1", Formula, "Suite de conversión de audio y vídeo")
                .homepage("https://ffmpeg.org")
                .location("/opt/homebrew/Cellar/ffmpeg/7.1.1")
                .deps(&["libpng", "openssl@3", "x264"])
                .upgrading_to("7.2.0"),
            entry("fzf", "0.60.3", Formula, "Buscador difuso para la terminal")
                .homepage("https://github.com/junegunn/fzf")
                .location("/opt/homebrew/Cellar/fzf/0.60.3"),
            entry("gh", "2.66.1", Formula, "GitHub desde la terminal")
                .homepage("https://cli.github.com")
                .location("/opt/homebrew/Cellar/gh/2.66.1"),
            entry("git", "2.49.0", Formula, "Control de versiones distribuido")
                .homepage("https://git-scm.com")
                .location("/opt/homebrew/Cellar/git/2.49.0")
                .deps(&["pcre2"]),
            entry("jq", "1.7.1", Formula, "Procesador de JSON")
                .homepage("https://jqlang.github.io/jq")
                .location("/opt/homebrew/Cellar/jq/1.7.1")
                .deps(&["oniguruma"]),
            entry("libpng", "1.6.45", Formula, "Biblioteca de imágenes PNG")
                .location("/opt/homebrew/Cellar/libpng/1.6.45"),
            entry("node", "24.4.1", Formula, "Runtime de JavaScript")
                .homepage("https://nodejs.org")
                .location("/opt/homebrew/Cellar/node/24.4.1")
                .deps(&["brotli", "icu4c@76"]),
            entry("openssl@3", "3.5.1", Formula, "Criptografía y TLS")
                .homepage("https://www.openssl.org")
                .location("/opt/homebrew/Cellar/openssl@3/3.5.1"),
            entry("python@3.13", "3.13.5", Formula, "Intérprete de Python")
                .homepage("https://www.python.org")
                .location("/opt/homebrew/Cellar/python@3.13/3.13.5"),
            entry("ripgrep", "14.1.1", Formula, "grep recursivo en Rust")
                .homepage("https://github.com/BurntSushi/ripgrep")
                .location("/opt/homebrew/Cellar/ripgrep/14.1.1"),
            entry("starship", "1.22.1", Formula, "Prompt rápido y configurable")
                .homepage("https://starship.rs")
                .location("/opt/homebrew/Cellar/starship/1.22.1"),
            entry("wget", "1.25.0", Formula, "Descargas HTTP y FTP")
                .homepage("https://www.gnu.org/software/wget")
                .location("/opt/homebrew/Cellar/wget/1.25.0"),
            entry("docker", "28.2.2", Formula, "Contenedores en la terminal")
                .homepage("https://docs.docker.com")
                .installable(),
            entry("htop", "3.4.1", Formula, "Monitor de procesos clásico").installable(),
            entry("iterm2", "3.6.1", Cask, "Emulador de terminal para macOS")
                .homepage("https://iterm2.com")
                .location("/Applications/iTerm.app"),
            entry("raycast", "1.99.2", Cask, "Lanzador de productividad")
                .homepage("https://raycast.com")
                .location("/Applications/Raycast.app"),
            entry(
                "visual-studio-code",
                "1.101.0",
                Cask,
                "Editor de código de Microsoft",
            )
            .homepage("https://code.visualstudio.com")
            .location("/Applications/Visual Studio Code.app"),
        ],
    }
}

pub(super) fn npm() -> DemoProvider {
    use PackageKind::GlobalPackage;
    DemoProvider {
        id: ProviderId::npm(),
        name: "npm",
        version: "11.5.1",
        binary: "npm",
        style: Style::Npm,
        installed: true,
        entries: vec![
            entry(
                "@anthropic-ai/claude-code",
                "1.0.60",
                GlobalPackage,
                "Agente de código en la terminal",
            )
            .homepage("https://docs.anthropic.com")
            .location("/opt/homebrew/lib/node_modules"),
            entry("corepack", "0.32.0", GlobalPackage, "Gestor de versiones de gestores")
                .location("/opt/homebrew/lib/node_modules"),
            entry("eslint", "9.30.0", GlobalPackage, "Linter de JavaScript")
                .homepage("https://eslint.org")
                .location("/opt/homebrew/lib/node_modules"),
            entry("npm", "11.5.1", GlobalPackage, "Gestor de paquetes de Node")
                .homepage("https://docs.npmjs.com")
                .location("/opt/homebrew/lib/node_modules/npm"),
            entry("pnpm", "10.13.1", GlobalPackage, "Gestor de paquetes eficiente")
                .homepage("https://pnpm.io")
                .location("/opt/homebrew/lib/node_modules"),
            entry("prettier", "3.6.2", GlobalPackage, "Formateador de código")
                .homepage("https://prettier.io")
                .location("/opt/homebrew/lib/node_modules"),
            entry("typescript", "5.8.3", GlobalPackage, "Tipos para JavaScript")
                .homepage("https://www.typescriptlang.org")
                .location("/opt/homebrew/lib/node_modules")
                .upgrading_to("5.9.2"),
            entry("vercel", "44.2.1", GlobalPackage, "Despliegues desde la terminal")
                .homepage("https://vercel.com")
                .location("/opt/homebrew/lib/node_modules"),
            entry("turbo", "2.5.4", GlobalPackage, "Caché de builds en monorepos")
                .installable(),
            entry("serve", "14.2.4", GlobalPackage, "Servidor estático").installable(),
        ],
    }
}

pub(super) fn pnpm() -> DemoProvider {
    use PackageKind::GlobalPackage;
    DemoProvider {
        id: ProviderId::pnpm(),
        name: "pnpm",
        version: "10.13.1",
        binary: "pnpm",
        style: Style::Pnpm,
        installed: true,
        entries: vec![
            entry("next", "15.4.1", GlobalPackage, "Framework de React")
                .homepage("https://nextjs.org")
                .location("~/Library/pnpm/global/5"),
            entry("react", "19.1.0", GlobalPackage, "Biblioteca de interfaces")
                .homepage("https://react.dev")
                .location("~/Library/pnpm/global/5"),
            entry("turbo", "2.5.4", GlobalPackage, "Caché de builds en monorepos")
                .homepage("https://turbo.build")
                .location("~/Library/pnpm/global/5"),
            entry("vitest", "3.2.4", GlobalPackage, "Tests con Vite")
                .homepage("https://vitest.dev")
                .location("~/Library/pnpm/global/5"),
            entry("zod", "3.25.67", GlobalPackage, "Validación de esquemas")
                .homepage("https://zod.dev")
                .location("~/Library/pnpm/global/5"),
            entry("nx", "21.3.0", GlobalPackage, "Monorepos a escala").installable(),
        ],
    }
}

pub(super) fn bun() -> DemoProvider {
    use PackageKind::GlobalPackage;
    DemoProvider {
        id: ProviderId::bun(),
        name: "bun",
        version: "1.2.19",
        binary: "bun",
        style: Style::Bun,
        installed: true,
        entries: vec![
            entry("bun-types", "1.2.19", GlobalPackage, "Tipos de la API de Bun")
                .location("~/.bun/install/global"),
            entry("drizzle-kit", "0.31.2", GlobalPackage, "Migraciones de SQL")
                .homepage("https://orm.drizzle.team")
                .location("~/.bun/install/global"),
            entry("hono", "4.8.3", GlobalPackage, "Framework HTTP ligero")
                .homepage("https://hono.dev")
                .location("~/.bun/install/global"),
            entry("typescript", "5.9.2", GlobalPackage, "Tipos para JavaScript")
                .homepage("https://www.typescriptlang.org")
                .location("~/.bun/install/global"),
            entry("esbuild", "0.25.6", GlobalPackage, "Empaquetador ultrarrápido")
                .installable(),
        ],
    }
}

pub(super) fn cargo() -> DemoProvider {
    use PackageKind::Tool;
    DemoProvider {
        id: ProviderId::cargo(),
        name: "cargo",
        version: "1.85.0",
        binary: "cargo",
        style: Style::Cargo,
        installed: true,
        entries: vec![
            entry("bat", "0.24.0", Tool, "Clone de cat con resaltado de sintaxis")
                .homepage("https://github.com/sharkdp/bat")
                .location("~/.cargo/bin/bat"),
            entry("ripgrep", "14.1.1", Tool, "Buscador recursivo ultrarrápido")
                .homepage("https://github.com/BurntSushi/ripgrep")
                .location("~/.cargo/bin/rg"),
        ],
    }
}

/// Catálogo de instaladores de demostración, con Magpie ya instalado.
pub fn installers() -> Vec<CurlInstallerStatus> {
    let magpie = CurlInstaller {
        id: "magpie".to_owned(),
        name: "Magpie".to_owned(),
        summary: "Graba la pantalla y ordena tus capturas con una sola tecla.".to_owned(),
        command: "curl -fsSL https://magpie.app/install.sh | sh".to_owned(),
        docs_url: "https://magpie.app/docs".to_owned(),
        binary: Some("magpie".to_owned()),
        home_relative_file: None,
        probe_paths: vec!["/Applications/Magpie.app".to_owned()],
        uninstall_command: Some("curl -fsSL https://magpie.app/install.sh | sh -s -- --uninstall".to_owned()),
    };
    let starship = CurlInstaller {
        id: "starship-installer".to_owned(),
        name: "Starship".to_owned(),
        summary: "Un prompt para cualquier shell, rápido y configurable.".to_owned(),
        command: "curl -fsSL https://starship.rs/install.sh | sh".to_owned(),
        docs_url: "https://starship.rs/guide".to_owned(),
        binary: Some("starship".to_owned()),
        home_relative_file: Some(".local/bin/starship".to_owned()),
        probe_paths: Vec::new(),
        uninstall_command: None,
    };
    let ohmyzsh = CurlInstaller {
        id: "ohmyzsh".to_owned(),
        name: "Oh My Zsh".to_owned(),
        summary: "Framework de configuración para zsh con temas y plugins.".to_owned(),
        command: "curl -fsSL https://raw.githubusercontent.com/ohmyzsh/ohmyzsh/master/tools/install.sh | sh".to_owned(),
        docs_url: "https://ohmyz.sh".to_owned(),
        binary: None,
        home_relative_file: Some(".oh-my-zsh/oh-my-zsh.sh".to_owned()),
        probe_paths: Vec::new(),
        uninstall_command: Some("curl -fsSL https://raw.githubusercontent.com/ohmyzsh/ohmyzsh/master/tools/uninstall.sh | sh".to_owned()),
    };
    let uv = CurlInstaller {
        id: "uv".to_owned(),
        name: "uv".to_owned(),
        summary: "Gestor de paquetes y entornos de Python, escrito en Rust.".to_owned(),
        command: "curl -LsSf https://astral.sh/uv/install.sh | sh".to_owned(),
        docs_url: "https://docs.astral.sh/uv".to_owned(),
        binary: Some("uv".to_owned()),
        home_relative_file: Some(".local/bin/uv".to_owned()),
        probe_paths: Vec::new(),
        uninstall_command: None,
    };
    vec![
        CurlInstallerStatus {
            installer: magpie,
            presence: CurlPresence::Installed {
                path: "/Applications/Magpie.app".to_owned(),
                version: Some("2.4.0".to_owned()),
            },
        },
        CurlInstallerStatus {
            installer: starship,
            presence: CurlPresence::Installed {
                path: "/Users/demo/.local/bin/starship".to_owned(),
                version: Some("1.22.1".to_owned()),
            },
        },
        CurlInstallerStatus {
            installer: ohmyzsh,
            presence: CurlPresence::Missing,
        },
        CurlInstallerStatus {
            installer: uv,
            presence: CurlPresence::Missing,
        },
    ]
}
