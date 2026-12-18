//! Homebrew provider.
//!
//! Ports `Sources/CellarProviders/HomebrewProvider.swift` including `BrewEnv`, `HomebrewList`
//! and `HomebrewJSON`.

use crate::support::{CommandJSON, CommandText, ProviderProbe, ToolCommand};
use curlbrew_core::{
    CommandRunning, InstalledPackage, Locating, PackageDetails, PackageKind, PackageName,
    PackageProvider, PackageRef, PackageUpgrade, PlannedCommand, ProviderAvailability,
    ProviderFailure, ProviderId, RemotePackage, SearchText,
};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Homebrew formulae and casks.
///
/// Casks are a macOS concept: Linuxbrew has no `--cask` listing, so the provider is built with
/// [`HomebrewProvider::with_casks`]`(false)` there and never runs a cask command.
pub struct HomebrewProvider<L: Locating, R: CommandRunning> {
    locator: L,
    runner: R,
    include_casks: bool,
}

impl<L: Locating, R: CommandRunning> HomebrewProvider<L, R> {
    /// Casks on macOS, formulae only everywhere else.
    pub fn new(locator: L, runner: R) -> Self {
        Self::with_casks(locator, runner, cfg!(target_os = "macos"))
    }

    /// Explicit cask support, so a Linuxbrew install and the tests behave deterministically.
    pub fn with_casks(locator: L, runner: R, include_casks: bool) -> Self {
        Self {
            locator,
            runner,
            include_casks,
        }
    }

    fn binary(&self) -> Result<String, ProviderFailure> {
        self.locator.locate("brew").ok_or_else(|| {
            ProviderFailure::new(ProviderId::homebrew(), "Homebrew no está instalado")
        })
    }

    fn flag(kind: PackageKind) -> &'static str {
        if kind == PackageKind::Cask {
            "--cask"
        } else {
            "--formula"
        }
    }

    /// A cask is only addressable when this provider was built with cask support.
    fn supports(&self, kind: PackageKind) -> bool {
        self.include_casks || kind != PackageKind::Cask
    }

    fn list(
        &self,
        brew: &str,
        kind: PackageKind,
        arguments: &[&str],
    ) -> Result<Vec<InstalledPackage>, ProviderFailure> {
        let summary = if kind == PackageKind::Cask {
            "Listar casks"
        } else {
            "Listar fórmulas"
        };
        let result = self.runner.collect(&ToolCommand::build(
            brew,
            arguments,
            summary,
            BrewEnv::read(),
            false,
        ));
        let text = CommandText::stdout(&result, &ProviderId::homebrew())?;
        Ok(HomebrewList::parse(&text, kind))
    }

    fn search_kind(
        &self,
        brew: &str,
        text: &str,
        kind: PackageKind,
        flag: &str,
    ) -> Result<Vec<RemotePackage>, ProviderFailure> {
        let result = self.runner.collect(&ToolCommand::build(
            brew,
            &["search", flag, "--", text],
            format!("Buscar {text} en Homebrew"),
            BrewEnv::read(),
            false,
        ));
        let output = CommandText::stdout(&result, &ProviderId::homebrew())?;
        Ok(HomebrewList::parse_search(&output, kind))
    }
}

impl<L: Locating, R: CommandRunning> PackageProvider for HomebrewProvider<L, R> {
    fn id(&self) -> ProviderId {
        ProviderId::homebrew()
    }

    fn display_name(&self) -> &str {
        "Homebrew"
    }

    fn availability(&self) -> ProviderAvailability {
        ProviderProbe::availability("brew", &self.locator, &self.runner, BrewEnv::read())
    }

    fn installed(&self) -> Result<Vec<InstalledPackage>, ProviderFailure> {
        let brew = self.binary()?;
        // A failing formula listing is reported as-is, without partials.
        let formulae = self.list(
            &brew,
            PackageKind::Formula,
            &["list", "--formula", "--versions"],
        )?;
        if !self.include_casks {
            return Ok(formulae);
        }
        match self.list(&brew, PackageKind::Cask, &["list", "--cask", "--versions"]) {
            Ok(casks) => {
                let mut packages = formulae;
                packages.extend(casks);
                Ok(packages)
            }
            // A cask from an untrusted tap must not discard the formulae already read.
            Err(failure) => {
                Err(ProviderFailure::new(failure.provider, failure.message).with_partial(formulae))
            }
        }
    }

    fn search(&self, query: &str) -> Result<Vec<RemotePackage>, ProviderFailure> {
        let Some(text) = SearchText::normalize(query) else {
            return Err(ProviderFailure::new(
                ProviderId::homebrew(),
                "La búsqueda tiene caracteres no válidos",
            ));
        };
        let brew = self.binary()?;
        let formulae = self.search_kind(&brew, &text, PackageKind::Formula, "--formula")?;
        if !self.include_casks {
            return Ok(formulae);
        }
        let casks = self.search_kind(&brew, &text, PackageKind::Cask, "--cask")?;
        let mut results = formulae;
        results.extend(casks);
        Ok(results)
    }

    fn details(&self, package: &InstalledPackage) -> Result<PackageDetails, ProviderFailure> {
        if !PackageName::is_valid(&package.name) {
            return Err(ProviderFailure::new(
                ProviderId::homebrew(),
                "Nombre no válido",
            ));
        }
        let brew = self.binary()?;
        let flag = Self::flag(package.kind);
        let result = self.runner.collect(&ToolCommand::build(
            brew,
            &["info", "--json=v2", flag, "--", &package.name],
            format!("Ficha de {}", package.name),
            BrewEnv::read(),
            false,
        ));
        let data = CommandJSON::data(&result, &ProviderId::homebrew(), false)?;
        HomebrewJSON::details(&data, package.kind)
    }

    fn upgrades(&self) -> Result<Vec<PackageUpgrade>, ProviderFailure> {
        let brew = self.binary()?;
        let result = self.runner.collect(&ToolCommand::build(
            brew,
            &["outdated", "--json=v2"],
            "Paquetes de Homebrew con actualización",
            BrewEnv::mutate(),
            false,
        ));
        let data = CommandJSON::data(&result, &ProviderId::homebrew(), false)?;
        HomebrewJSON::upgrades(&data)
    }

    fn plan_install(&self, package: &PackageRef) -> Option<PlannedCommand> {
        if !PackageName::is_valid(&package.name) || !self.supports(package.kind) {
            return None;
        }
        let brew = self.locator.locate("brew")?;
        Some(ToolCommand::build(
            brew,
            &["install", Self::flag(package.kind), "--", &package.name],
            format!("Instalar {} con Homebrew", package.name),
            BrewEnv::mutate(),
            true,
        ))
    }

    fn plan_uninstall(&self, package: &InstalledPackage) -> Option<PlannedCommand> {
        if !PackageName::is_valid(&package.name) || !self.supports(package.kind) {
            return None;
        }
        let brew = self.locator.locate("brew")?;
        Some(ToolCommand::build(
            brew,
            &["uninstall", Self::flag(package.kind), "--", &package.name],
            format!("Desinstalar {} con Homebrew", package.name),
            BrewEnv::mutate(),
            false,
        ))
    }

    fn plan_upgrade(&self, package: Option<&InstalledPackage>) -> Option<PlannedCommand> {
        let brew = self.locator.locate("brew")?;
        let Some(package) = package else {
            return Some(ToolCommand::build(
                brew,
                &["upgrade"],
                "Actualizar fórmulas y casks desactualizados",
                BrewEnv::mutate(),
                true,
            ));
        };
        if !PackageName::is_valid(&package.name) || !self.supports(package.kind) {
            return None;
        }
        Some(ToolCommand::build(
            brew,
            &["upgrade", Self::flag(package.kind), "--", &package.name],
            format!("Actualizar {} con Homebrew", package.name),
            BrewEnv::mutate(),
            true,
        ))
    }
}

/// Environment Homebrew runs with: reading commands stay quiet, mutating commands stay uncoloured.
pub struct BrewEnv;

impl BrewEnv {
    /// Read-only listings: no auto-update, no colour, no env hints.
    pub fn read() -> BTreeMap<String, String> {
        env(&[
            ("HOMEBREW_NO_AUTO_UPDATE", "1"),
            ("HOMEBREW_COLOR", "0"),
            ("HOMEBREW_NO_ENV_HINTS", "1"),
        ])
    }

    /// Install/uninstall/upgrade: deterministic output for the PTY log.
    pub fn mutate() -> BTreeMap<String, String> {
        env(&[
            ("HOMEBREW_COLOR", "0"),
            ("HOMEBREW_NO_COLOR", "1"),
            ("NO_COLOR", "1"),
            ("TERM", "xterm-256color"),
            ("HOMEBREW_NO_ENV_HINTS", "1"),
            ("CI", "1"),
        ])
    }
}

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

/// `brew list` and `brew search` text output.
pub struct HomebrewList;

impl HomebrewList {
    /// One package per line, `<name> <version>…`; empty versions become `desconocida`.
    pub fn parse(text: &str, kind: PackageKind) -> Vec<InstalledPackage> {
        text.lines()
            .filter_map(|raw| {
                let line = raw.trim();
                let mut parts = line.split([' ', '\t']).filter(|part| !part.is_empty());
                let name = parts.next()?;
                if !PackageName::is_valid(name) {
                    return None;
                }
                let version = parts.collect::<Vec<_>>().join(", ");
                let version = if version.is_empty() {
                    "desconocida".to_owned()
                } else {
                    version
                };
                Some(InstalledPackage::new(
                    name,
                    version,
                    ProviderId::homebrew(),
                    kind,
                ))
            })
            .collect()
    }

    /// `brew search` prints bare names, one per line.
    pub fn parse_search(text: &str, kind: PackageKind) -> Vec<RemotePackage> {
        text.lines()
            .filter_map(|raw| {
                let name = raw.trim();
                if !PackageName::is_valid(name) {
                    return None;
                }
                Some(RemotePackage::new(
                    name,
                    "",
                    "",
                    ProviderId::homebrew(),
                    kind,
                ))
            })
            .collect()
    }
}

/// `brew info --json=v2` and `brew outdated --json=v2`.
pub struct HomebrewJSON;

impl HomebrewJSON {
    /// Description, homepage and dependencies for the first row of the requested kind.
    pub fn details(data: &str, kind: PackageKind) -> Result<PackageDetails, ProviderFailure> {
        let root = Self::object(data)?;
        if kind == PackageKind::Cask {
            let cask = Self::rows(root.get("casks"))
                .into_iter()
                .next()
                .unwrap_or_default();
            return Ok(PackageDetails {
                summary: string(&cask, "desc"),
                homepage: optional_string(&cask, "homepage"),
                ..PackageDetails::default()
            });
        }
        let formula = Self::rows(root.get("formulae"))
            .into_iter()
            .next()
            .unwrap_or_default();
        Ok(PackageDetails {
            summary: string(&formula, "desc"),
            homepage: optional_string(&formula, "homepage"),
            dependencies: formula
                .get("dependencies")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(ToOwned::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            pinned: formula
                .get("pinned")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            ..PackageDetails::default()
        })
    }

    /// Outdated formulae followed by outdated casks.
    pub fn upgrades(data: &str) -> Result<Vec<PackageUpgrade>, ProviderFailure> {
        let root = Self::object(data)?;
        let mut upgrades = Self::read(&Self::rows(root.get("formulae")), PackageKind::Formula);
        upgrades.extend(Self::read(
            &Self::rows(root.get("casks")),
            PackageKind::Cask,
        ));
        Ok(upgrades)
    }

    fn object(data: &str) -> Result<Map<String, Value>, ProviderFailure> {
        match serde_json::from_str::<Value>(data) {
            Ok(Value::Object(object)) => Ok(object),
            Ok(_) => Err(ProviderFailure::new(
                ProviderId::homebrew(),
                "JSON de Homebrew no reconocido",
            )),
            Err(_) => Err(ProviderFailure::new(
                ProviderId::homebrew(),
                "JSON de Homebrew no válido",
            )),
        }
    }

    fn rows(value: Option<&Value>) -> Vec<Map<String, Value>> {
        value
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_object).cloned().collect())
            .unwrap_or_default()
    }

    fn read(rows: &[Map<String, Value>], kind: PackageKind) -> Vec<PackageUpgrade> {
        rows.iter()
            .filter_map(|row| {
                let name = row.get("name").and_then(Value::as_str)?;
                if !PackageName::is_valid(name) {
                    return None;
                }
                let installed = match row.get("installed_versions") {
                    Some(Value::Array(versions)) => versions
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", "),
                    Some(Value::String(version)) => version.clone(),
                    _ => String::new(),
                };
                let available = row
                    .get("current_version")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if available.is_empty() || available == installed {
                    return None;
                }
                Some(PackageUpgrade::new(
                    name,
                    ProviderId::homebrew(),
                    kind,
                    installed,
                    available,
                    row.get("pinned").and_then(Value::as_bool).unwrap_or(false),
                ))
            })
            .collect()
    }
}

fn string(object: &Map<String, Value>, key: &str) -> String {
    object
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn optional_string(object: &Map<String, Value>, key: &str) -> Option<String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}
