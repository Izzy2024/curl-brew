//! Datos y gestores de demostración.
//!
//! Las escenas de `--scene` y las pruebas headless necesitan un estado ya poblado, sin depender
//! de que este Mac tenga `brew`, `npm`, `pnpm`, `bun` o `cargo` instalados. Este módulo construye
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
    Cargo,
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
            (Self::Cargo, Verb::Install | Verb::Upgrade) => {
                vec!["cargo".into(), "install".into(), "--locked".into(), "--".into()]
            }
            (Self::Cargo, Verb::Uninstall) => {
                vec!["cargo".into(), "uninstall".into(), "--".into()]
            }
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

mod catalog;

pub use catalog::installers;

use catalog::{bun, cargo, homebrew, npm, pnpm};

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
        Arc::new(cargo()),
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
    state.show_notice("Cinco gestores leídos · 3 actualizaciones pendientes", false);
    Demo { state, runner }
}

fn locator_paths() -> HashMap<String, String> {
    [
        ("brew", "/opt/homebrew/bin/brew"),
        ("npm", "/opt/homebrew/bin/npm"),
        ("pnpm", "/opt/homebrew/bin/pnpm"),
        ("bun", "/Users/demo/.bun/bin/bun"),
        ("cargo", "/Users/demo/.cargo/bin/cargo"),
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
        (Style::Cargo, vec!["ripgrep", "bat"]),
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
    fn demo_has_five_managers_and_three_upgrades() {
        let demo = demo();
        assert_eq!(demo.state.snapshots.len(), 5);
        assert_eq!(demo.state.total_upgrade_count(), 3);
        assert!(demo.state.installers.iter().any(|s| s.id() == "magpie"));
        assert!(demo.state.packages.iter().any(|p| p.provider == ProviderId::cargo() && p.kind == PackageKind::Tool));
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
