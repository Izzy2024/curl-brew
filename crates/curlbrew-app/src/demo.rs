//! Datos y gestores de demostración.
//!
//! Las escenas de `--scene` y las pruebas headless necesitan un estado ya poblado, sin depender
//! de que este Mac tenga `brew`, `npm`, `pnpm` o `bun` instalados. Este módulo construye
//! [`AppState`] con gestores falsos pero realistas, un ejecutor [`ScriptedRunner`] que nunca toca
//! el sistema y un catálogo de instaladores fijo, e inyecta todo por el mismo constructor que usa
//! la producción ([`AppState::with_backends`]).

use std::collections::HashMap;
use std::sync::Arc;

use curlbrew_core::{
    CommandRunning, InstalledPackage, PackageDetails, PackageKind, PackageProvider, PackageRef,
    PackageUpgrade, PlannedCommand, ProviderAvailability, ProviderFailure, ProviderId,
    RemotePackage, Script, ScriptedRunner, StaticLocator,
};
use curlbrew_providers::{CurlInstaller, CurlInstallerStatus, CurlPresence};

use crate::state::{AppState, Section};

/// Un paquete del catálogo de demostración.
struct Entry {
    name: &'static str,
    version: &'static str,
    kind: PackageKind,
    summary: &'static str,
    homepage: Option<&'static str>,
    location: Option<&'static str>,
    dependencies: &'static [&'static str],
    /// Versión publicada cuando hay una actualización pendiente.
    upgrade: Option<&'static str>,
    /// Se ofrece en la búsqueda del diálogo de instalación.
    installable: bool,
}

const fn entry(
    name: &'static str,
    version: &'static str,
    kind: PackageKind,
    summary: &'static str,
) -> Entry {
    Entry {
        name,
        version,
        kind,
        summary,
        homepage: None,
        location: None,
        dependencies: &[],
        upgrade: None,
        installable: false,
    }
}

impl Entry {
    const fn homepage(mut self, url: &'static str) -> Self {
        self.homepage = Some(url);
        self
    }

    const fn location(mut self, path: &'static str) -> Self {
        self.location = Some(path);
        self
    }

    const fn deps(mut self, deps: &'static [&'static str]) -> Self {
        self.dependencies = deps;
        self
    }

    const fn upgrading_to(mut self, version: &'static str) -> Self {
        self.upgrade = Some(version);
        self
    }

    const fn installable(mut self) -> Self {
        self.installable = true;
        self
    }
}

/// Cómo invoca los comandos cada gestor de demostración.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Brew,
    Npm,
    Pnpm,
    Bun,
}

impl Style {
    fn command(self, verb: Verb, name: Option<&str>) -> PlannedCommand {
        let mut argv: Vec<String> = match (self, verb) {
            (Self::Brew, Verb::Install) => vec!["brew".into(), "install".into()],
            (Self::Brew, Verb::Uninstall) => vec!["brew".into(), "uninstall".into()],
            (Self::Brew, Verb::Upgrade) => vec!["brew".into(), "upgrade".into()],
            (Self::Npm, Verb::Install) => vec!["npm".into(), "install".into(), "-g".into()],
            (Self::Npm, Verb::Uninstall) => vec!["npm".into(), "uninstall".into(), "-g".into()],
            (Self::Npm, Verb::Upgrade) => vec!["npm".into(), "update".into(), "-g".into()],
            (Self::Pnpm, Verb::Install) => vec!["pnpm".into(), "add".into(), "-g".into()],
            (Self::Pnpm, Verb::Uninstall) => vec!["pnpm".into(), "remove".into(), "-g".into()],
            (Self::Pnpm, Verb::Upgrade) => vec!["pnpm".into(), "update".into(), "-g".into()],
            (Self::Bun, Verb::Install) => vec!["bun".into(), "add".into(), "-g".into()],
            (Self::Bun, Verb::Uninstall) => vec!["bun".into(), "remove".into(), "-g".into()],
            (Self::Bun, Verb::Upgrade) => vec!["bun".into(), "update".into(), "-g".into()],
        };
        if let Some(name) = name {
            argv.push(name.to_owned());
        }
        let summary = argv.join(" ");
        PlannedCommand::new(argv, summary)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verb {
    Install,
    Uninstall,
    Upgrade,
}

/// Un gestor de paquetes de demostración.
struct DemoProvider {
    id: ProviderId,
    name: &'static str,
    version: &'static str,
    binary: &'static str,
    style: Style,
    installed: bool,
    entries: Vec<Entry>,
}

impl DemoProvider {
    fn packages(&self) -> Vec<InstalledPackage> {
        self.entries
            .iter()
            .map(|e| {
                InstalledPackage::new(e.name, e.version, self.id.clone(), e.kind)
                    .with_summary(e.summary)
                    .with_location(e.location.map(ToOwned::to_owned))
            })
            .collect()
    }
}

impl PackageProvider for DemoProvider {
    fn id(&self) -> ProviderId {
        self.id.clone()
    }

    fn display_name(&self) -> &str {
        self.name
    }

    fn availability(&self) -> ProviderAvailability {
        if self.installed {
            ProviderAvailability::Available {
                version: self.version.to_owned(),
                binary: self.binary.to_owned(),
            }
        } else {
            ProviderAvailability::Missing {
                expected_binary: self.binary.to_owned(),
            }
        }
    }

    fn installed(&self) -> Result<Vec<InstalledPackage>, ProviderFailure> {
        Ok(self.packages())
    }

    fn search(&self, query: &str) -> Result<Vec<RemotePackage>, ProviderFailure> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Ok(Vec::new());
        }
        Ok(self
            .entries
            .iter()
            .filter(|e| e.installable && e.name.to_lowercase().contains(&needle))
            .map(|e| {
                RemotePackage::new(e.name, e.version, e.summary, self.id.clone(), e.kind)
            })
            .collect())
    }

    fn details(&self, package: &InstalledPackage) -> Result<PackageDetails, ProviderFailure> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.name == package.name)
            .ok_or_else(|| ProviderFailure::new(self.id.clone(), "no está en el catálogo"))?;
        Ok(PackageDetails {
            summary: entry.summary.to_owned(),
            homepage: entry.homepage.map(ToOwned::to_owned),
            location: entry.location.map(ToOwned::to_owned),
            dependencies: entry.dependencies.iter().map(|d| (*d).to_owned()).collect(),
            pinned: false,
        })
    }

    fn upgrades(&self) -> Result<Vec<PackageUpgrade>, ProviderFailure> {
        Ok(self
            .entries
            .iter()
            .filter_map(|e| {
                e.upgrade.map(|next| {
                    PackageUpgrade::new(
                        e.name,
                        self.id.clone(),
                        e.kind,
                        e.version,
                        next,
                        false,
                    )
                })
            })
            .collect())
    }

    fn plan_install(&self, package: &PackageRef) -> Option<PlannedCommand> {
        Some(self.style.command(Verb::Install, Some(&package.name)))
    }

    fn plan_uninstall(&self, package: &InstalledPackage) -> Option<PlannedCommand> {
        Some(self.style.command(Verb::Uninstall, Some(&package.name)))
    }

    fn plan_upgrade(&self, package: Option<&InstalledPackage>) -> Option<PlannedCommand> {
        Some(self.style.command(Verb::Upgrade, package.map(|p| p.name.as_str())))
    }
}

fn homebrew() -> DemoProvider {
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

fn npm() -> DemoProvider {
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

fn pnpm() -> DemoProvider {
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

fn bun() -> DemoProvider {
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

/// Un estado de demostración y el ejecutor usado, para poder comprobar qué corrió.
pub struct Demo {
    /// Estado listo para el primer fotograma.
    pub state: AppState,
    /// Ejecutor compartido por todos los comandos lanzados desde este estado. Solo lo leen las
    /// pruebas (`tests/ui_headless.rs`), que comprueban que proponer no ejecuta.
    #[allow(dead_code)]
    pub runner: Arc<ScriptedRunner>,
}

/// Estado de demostración completo: gestores falsos, instaladores fijos y datos ya leídos.
pub fn demo() -> Demo {
    let providers: Vec<Arc<dyn PackageProvider>> = vec![
        Arc::new(homebrew()),
        Arc::new(npm()),
        Arc::new(pnpm()),
        Arc::new(bun()),
    ];
    let runner = Arc::new(ScriptedRunner::new());
    seed_scripts(&runner);
    let process: Arc<dyn CommandRunning> = runner.clone();
    let shell: Arc<dyn CommandRunning> = runner.clone();
    let locator: Arc<dyn curlbrew_core::Locating> = Arc::new(StaticLocator::new(locator_paths()));
    let mut state = AppState::with_backends(providers, process, shell, locator)
        .with_installers(installers())
        .with_version("1.0.0");
    state.reload_blocking();
    state.show_notice("Cuatro gestores leídos · 3 actualizaciones pendientes", false);
    Demo { state, runner }
}

fn locator_paths() -> HashMap<String, String> {
    [
        ("brew", "/opt/homebrew/bin/brew"),
        ("npm", "/opt/homebrew/bin/npm"),
        ("pnpm", "/opt/homebrew/bin/pnpm"),
        ("bun", "/Users/demo/.bun/bin/bun"),
        ("magpie", "/Applications/Magpie.app/Contents/MacOS/magpie"),
        ("starship", "/Users/demo/.local/bin/starship"),
    ]
    .into_iter()
    .map(|(name, path)| (name.to_owned(), path.to_owned()))
    .collect()
}

/// Guiones para que cualquier comando de la demo "funcione" sin tocar el sistema.
fn seed_scripts(runner: &ScriptedRunner) {
    for (style, packages) in [
        (Style::Brew, vec!["btop", "ffmpeg", "docker", "htop"]),
        (Style::Npm, vec!["typescript", "turbo", "serve"]),
        (Style::Pnpm, vec!["nx"]),
        (Style::Bun, vec!["esbuild"]),
    ] {
        for name in packages {
            for verb in [Verb::Install, Verb::Uninstall, Verb::Upgrade] {
                let command = style.command(verb, Some(name));
                let what = match verb {
                    Verb::Install => "instalado",
                    Verb::Uninstall => "desinstalado",
                    Verb::Upgrade => "actualizado",
                };
                runner.set(
                    &command.argv,
                    Script::ok(format!(
                        "==> {name}\n{name} {what} correctamente\n"
                    )),
                );
            }
        }
        let all = style.command(Verb::Upgrade, None);
        runner.set(
            &all.argv,
            Script::ok(format!("{}\n3 paquetes actualizados\n", all.summary)),
        );
    }
}

/// Estado de una de las escenas de `--scene`.
pub fn scene(name: &str) -> Demo {
    let mut demo = demo();
    // Cada escena fija su apariencia para que las capturas no dependan del sistema.
    demo.state.force_dark = Some(false);
    match name {
        "dark-overview" => {
            demo.state.force_dark = Some(true);
        }
        "provider" => {
            let homebrew_id = ProviderId::homebrew();
            demo.state.open_provider(homebrew_id.clone());
            let package = demo
                .state
                .packages_for(&homebrew_id)
                .into_iter()
                .find(|p| p.name == "btop");
            demo.state.select_now(package);
            demo.state.dismiss_notice();
        }
        "confirm" => {
            let homebrew_id = ProviderId::homebrew();
            demo.state.open_provider(homebrew_id);
            let package = demo
                .state
                .packages
                .iter()
                .find(|p| p.name == "btop")
                .cloned();
            if let Some(package) = package {
                demo.state.propose_upgrade(&package);
            }
            demo.state.dismiss_notice();
        }
        "installers" => {
            demo.state.select_section(Section::Installers);
            demo.state.select_installer("magpie");
            demo.state.dismiss_notice();
        }
        _ => {}
    }
    demo
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_has_four_managers_and_three_upgrades() {
        let demo = demo();
        assert_eq!(demo.state.snapshots.len(), 4);
        assert_eq!(demo.state.total_upgrade_count(), 3);
        assert!(demo.state.installers.iter().any(|s| s.id() == "magpie"));
    }

    #[test]
    fn every_scene_loads_its_data() {
        for name in ["overview", "dark-overview", "provider", "confirm", "installers"] {
            let demo = scene(name);
            assert!(!demo.state.packages.is_empty(), "escena {name}");
            assert!(demo.runner.ran().is_empty(), "escena {name} no ejecuta nada");
        }
    }
}
