//! `npm` and `pnpm` providers.
//!
//! Ports `Sources/CellarProviders/JSProviders.swift` including `RegistryClient`.

use crate::parse::{DependencyJSON, JSUpgrades, RegistrySearch};
use crate::support::{CommandJSON, CommandText, ProviderProbe, ToolCommand, javascript_details};
use curlbrew_core::{
    CommandRunning, InstalledPackage, Locating, PackageDetails, PackageKind, PackageName,
    PackageProvider, PackageRef, PackageUpgrade, PlannedCommand, ProviderAvailability,
    ProviderFailure, ProviderId, RemotePackage, SearchText,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Environment for `npm install`: log level `http` keeps the PTY log readable, `NO_COLOR` strips
/// escape codes.
fn npm_install_env() -> BTreeMap<String, String> {
    [("npm_config_loglevel", "http"), ("NO_COLOR", "1")]
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

/// Global `npm` packages.
pub struct NpmProvider<L: Locating, R: CommandRunning> {
    locator: L,
    runner: R,
}

impl<L: Locating, R: CommandRunning> NpmProvider<L, R> {
    pub fn new(locator: L, runner: R) -> Self {
        Self { locator, runner }
    }

    fn binary(&self) -> Result<String, ProviderFailure> {
        self.locator
            .locate("npm")
            .ok_or_else(|| ProviderFailure::new(ProviderId::npm(), "npm no está instalado"))
    }

    fn plan(
        &self,
        name: &str,
        arguments: &[&str],
        summary: String,
        environment: BTreeMap<String, String>,
    ) -> Option<PlannedCommand> {
        if !PackageName::is_valid(name) {
            return None;
        }
        let npm = self.locator.locate("npm")?;
        Some(ToolCommand::build(
            npm,
            arguments,
            summary,
            environment,
            false,
        ))
    }

    fn json(
        &self,
        npm: &str,
        arguments: &[&str],
        summary: &str,
    ) -> Result<String, ProviderFailure> {
        let result = self
            .runner
            .collect(&ToolCommand::make(npm, arguments, summary));
        CommandJSON::data(&result, &ProviderId::npm(), true)
    }

    fn modules_root(&self, npm: &str) -> Result<PathBuf, ProviderFailure> {
        let result = self.runner.collect(&ToolCommand::make(
            npm,
            &["root", "--global"],
            "Raíz global de npm",
        ));
        let path = CommandText::stdout(&result, &ProviderId::npm())?;
        let path = path.trim();
        if !path.starts_with('/') {
            return Err(ProviderFailure::new(
                ProviderId::npm(),
                "raíz global de npm no válida",
            ));
        }
        Ok(PathBuf::from(path))
    }
}

impl<L: Locating, R: CommandRunning> PackageProvider for NpmProvider<L, R> {
    fn id(&self) -> ProviderId {
        ProviderId::npm()
    }

    fn display_name(&self) -> &str {
        "npm"
    }

    fn availability(&self) -> ProviderAvailability {
        ProviderProbe::availability("npm", &self.locator, &self.runner, BTreeMap::new())
    }

    fn installed(&self) -> Result<Vec<InstalledPackage>, ProviderFailure> {
        let npm = self.binary()?;
        let data = self.json(
            &npm,
            &["ls", "--global", "--depth=0", "--json"],
            "Paquetes globales de npm",
        )?;
        let packages = DependencyJSON::packages(&data, &ProviderId::npm())?;
        let root = self.modules_root(&npm)?;
        Ok(packages
            .into_iter()
            .map(|package| {
                let location = crate::support::JSPaths::package_directory(&root, &package.name)
                    .to_string_lossy()
                    .into_owned();
                InstalledPackage {
                    location: Some(location),
                    ..package
                }
            })
            .collect())
    }

    fn search(&self, query: &str) -> Result<Vec<RemotePackage>, ProviderFailure> {
        RegistryClient::search(
            query,
            &ProviderId::npm(),
            PackageKind::GlobalPackage,
            &self.locator,
            &self.runner,
        )
    }

    fn details(&self, package: &InstalledPackage) -> Result<PackageDetails, ProviderFailure> {
        Ok(javascript_details(package))
    }

    fn upgrades(&self) -> Result<Vec<PackageUpgrade>, ProviderFailure> {
        let npm = self.binary()?;
        let data = self.json(
            &npm,
            &["outdated", "--global", "--json"],
            "Actualizaciones globales de npm",
        )?;
        JSUpgrades::parse(&data, &ProviderId::npm())
    }

    fn plan_install(&self, package: &PackageRef) -> Option<PlannedCommand> {
        self.plan(
            &package.name,
            &["install", "--global", "--", &package.name],
            format!("Instalar {} con npm", package.name),
            npm_install_env(),
        )
    }

    fn plan_uninstall(&self, package: &InstalledPackage) -> Option<PlannedCommand> {
        self.plan(
            &package.name,
            &["uninstall", "--global", "--", &package.name],
            format!("Desinstalar {} con npm", package.name),
            BTreeMap::new(),
        )
    }

    fn plan_upgrade(&self, package: Option<&InstalledPackage>) -> Option<PlannedCommand> {
        let package = package?;
        self.plan_upgrade_list(std::slice::from_ref(package))
    }

    /// `npm update -g` rebuilds the whole global tree and aborts with `EUNSUPPORTEDPROTOCOL` when
    /// any other package has a `workspace:*` dependency, so upgrading is `install <name>@latest`.
    /// Several names in one `install` still share a transaction (an `EACCES` on the cache aborts
    /// the rest), so "upgrade everything" goes through [`PackageProvider::plan_upgrade_commands`].
    fn plan_upgrade_list(&self, packages: &[InstalledPackage]) -> Option<PlannedCommand> {
        let mut names: Vec<&str> = packages
            .iter()
            .map(|package| package.name.as_str())
            .filter(|name| PackageName::is_valid(name))
            .collect();
        names.sort_unstable();
        if names.is_empty() {
            return None;
        }
        let npm = self.locator.locate("npm")?;
        let summary = if names.len() == 1 {
            format!("Actualizar {} con npm", names[0])
        } else {
            format!("Actualizar {} paquetes globales de npm", names.len())
        };
        let latest: Vec<String> = names.iter().map(|name| format!("{name}@latest")).collect();
        let mut arguments = vec!["install", "--global", "--"];
        arguments.extend(latest.iter().map(String::as_str));
        Some(ToolCommand::build(
            npm,
            &arguments,
            summary,
            npm_install_env(),
            false,
        ))
    }
}

/// Global `pnpm` packages.
pub struct PnpmProvider<L: Locating, R: CommandRunning> {
    locator: L,
    runner: R,
}

impl<L: Locating, R: CommandRunning> PnpmProvider<L, R> {
    pub fn new(locator: L, runner: R) -> Self {
        Self { locator, runner }
    }

    fn binary(&self) -> Result<String, ProviderFailure> {
        self.locator
            .locate("pnpm")
            .ok_or_else(|| ProviderFailure::new(ProviderId::pnpm(), "pnpm no está instalado"))
    }

    fn plan(&self, name: &str, arguments: &[&str], summary: String) -> Option<PlannedCommand> {
        if !PackageName::is_valid(name) {
            return None;
        }
        let pnpm = self.locator.locate("pnpm")?;
        Some(ToolCommand::make(pnpm, arguments, summary))
    }
}

impl<L: Locating, R: CommandRunning> PackageProvider for PnpmProvider<L, R> {
    fn id(&self) -> ProviderId {
        ProviderId::pnpm()
    }

    fn display_name(&self) -> &str {
        "pnpm"
    }

    fn availability(&self) -> ProviderAvailability {
        ProviderProbe::availability("pnpm", &self.locator, &self.runner, BTreeMap::new())
    }

    fn installed(&self) -> Result<Vec<InstalledPackage>, ProviderFailure> {
        let pnpm = self.binary()?;
        let result = self.runner.collect(&ToolCommand::make(
            pnpm,
            &["list", "--global", "--depth", "0", "--json"],
            "Paquetes globales de pnpm",
        ));
        let data = CommandJSON::data(&result, &ProviderId::pnpm(), true)?;
        DependencyJSON::packages(&data, &ProviderId::pnpm())
    }

    fn search(&self, query: &str) -> Result<Vec<RemotePackage>, ProviderFailure> {
        RegistryClient::search(
            query,
            &ProviderId::pnpm(),
            PackageKind::GlobalPackage,
            &self.locator,
            &self.runner,
        )
    }

    fn details(&self, package: &InstalledPackage) -> Result<PackageDetails, ProviderFailure> {
        Ok(javascript_details(package))
    }

    fn upgrades(&self) -> Result<Vec<PackageUpgrade>, ProviderFailure> {
        let pnpm = self.binary()?;
        let result = self.runner.collect(&ToolCommand::make(
            pnpm,
            &["outdated", "--global", "--json"],
            "Actualizaciones globales de pnpm",
        ));
        let data = CommandJSON::data(&result, &ProviderId::pnpm(), true)?;
        JSUpgrades::parse(&data, &ProviderId::pnpm())
    }

    fn plan_install(&self, package: &PackageRef) -> Option<PlannedCommand> {
        self.plan(
            &package.name,
            &["add", "--global", "--", &package.name],
            format!("Instalar {} con pnpm", package.name),
        )
    }

    fn plan_uninstall(&self, package: &InstalledPackage) -> Option<PlannedCommand> {
        self.plan(
            &package.name,
            &["remove", "--global", "--", &package.name],
            format!("Desinstalar {} con pnpm", package.name),
        )
    }

    fn plan_upgrade(&self, package: Option<&InstalledPackage>) -> Option<PlannedCommand> {
        let pnpm = self.locator.locate("pnpm")?;
        let Some(package) = package else {
            return Some(ToolCommand::make(
                pnpm,
                &["update", "--global"],
                "Actualizar paquetes globales de pnpm",
            ));
        };
        if !PackageName::is_valid(&package.name) {
            return None;
        }
        Some(ToolCommand::make(
            pnpm,
            &["update", "--global", "--", &package.name],
            format!("Actualizar {} con pnpm", package.name),
        ))
    }
}

/// Registry search shared by `npm`, `pnpm` and `bun`, run through the `curl` binary.
pub struct RegistryClient;

impl RegistryClient {
    /// Search the public npm registry for `query`.
    pub fn search<L, R>(
        query: &str,
        provider: &ProviderId,
        kind: PackageKind,
        locator: &L,
        runner: &R,
    ) -> Result<Vec<RemotePackage>, ProviderFailure>
    where
        L: Locating + ?Sized,
        R: CommandRunning + ?Sized,
    {
        let Some(text) = SearchText::normalize(query) else {
            return Err(ProviderFailure::new(
                provider.clone(),
                "La búsqueda tiene caracteres no válidos",
            ));
        };
        let Some(curl) = locator.locate("curl") else {
            return Err(ProviderFailure::new(
                provider.clone(),
                "curl no está instalado",
            ));
        };
        let url = format!(
            "https://registry.npmjs.org/-/v1/search?text={}&size=15",
            percent_encode(&text)
        );
        let result = runner.collect(&ToolCommand::make(
            curl,
            &["-fsSL", "--max-time", "20", &url],
            format!("Buscar {text} en el registro npm"),
        ));
        let data = CommandJSON::data(&result, provider, false)?;
        RegistrySearch::parse(&data, provider, kind)
    }
}

/// Percent-encodes everything outside `[A-Za-z0-9-._~]`, as `addingPercentEncoding` does.
fn percent_encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        let character = byte as char;
        if character.is_ascii_alphanumeric() || matches!(character, '-' | '.' | '_' | '~') {
            encoded.push(character);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}
