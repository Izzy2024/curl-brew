//! Bun provider.
//!
//! Ports `Sources/CellarProviders/BunProvider.swift`. Inventory comes exclusively from
//! `~/.bun/install/global/package.json`: `bun outdated --global` walks parent directories and can
//! report an unrelated project, so it is never run.

use crate::js::RegistryClient;
use crate::support::{JSPaths, ProviderProbe, ToolCommand, javascript_details};
use curlbrew_core::{
    CommandRunning, InstalledPackage, Locating, PackageDetails, PackageKind, PackageName,
    PackageProvider, PackageRef, PackageUpgrade, PlannedCommand, ProviderAvailability,
    ProviderFailure, ProviderId, RemotePackage,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Global `bun` packages read from the bun manifest.
pub struct BunProvider<L: Locating, R: CommandRunning> {
    locator: L,
    runner: R,
    global_root: PathBuf,
}

impl<L: Locating, R: CommandRunning> BunProvider<L, R> {
    /// Uses `~/.bun/install/global` as the global root.
    pub fn new(locator: L, runner: R) -> Self {
        let home = std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from);
        Self::with_global_root(locator, runner, home.join(".bun/install/global"))
    }

    /// Uses an explicit global root, so tests never touch the real home directory.
    pub fn with_global_root(locator: L, runner: R, global_root: impl Into<PathBuf>) -> Self {
        Self {
            locator,
            runner,
            global_root: global_root.into(),
        }
    }

    fn plan(&self, name: &str, arguments: &[&str], summary: String) -> Option<PlannedCommand> {
        if !PackageName::is_valid(name) {
            return None;
        }
        let bun = self.locator.locate("bun")?;
        Some(ToolCommand::make(bun, arguments, summary))
    }
}

impl<L: Locating, R: CommandRunning> PackageProvider for BunProvider<L, R> {
    fn id(&self) -> ProviderId {
        ProviderId::bun()
    }

    fn display_name(&self) -> &str {
        "bun"
    }

    fn availability(&self) -> ProviderAvailability {
        ProviderProbe::availability("bun", &self.locator, &self.runner, BTreeMap::new())
    }

    fn installed(&self) -> Result<Vec<InstalledPackage>, ProviderFailure> {
        if self.locator.locate("bun").is_none() {
            return Err(ProviderFailure::new(
                ProviderId::bun(),
                "Bun no está instalado",
            ));
        }
        let manifest = self.global_root.join("package.json");
        if !manifest.exists() {
            return Ok(Vec::new());
        }
        let text = std::fs::read_to_string(&manifest).map_err(|_| {
            ProviderFailure::new(
                ProviderId::bun(),
                format!("No se pudo leer {}", manifest.display()),
            )
        })?;
        let object: serde_json::Map<String, Value> = match serde_json::from_str(&text) {
            Ok(Value::Object(object)) => object,
            Ok(_) => serde_json::Map::new(),
            Err(_) => {
                return Err(ProviderFailure::new(
                    ProviderId::bun(),
                    "package.json global de Bun no es JSON",
                ));
            }
        };
        let mut dependencies: Vec<(&String, &Value)> = object
            .get("dependencies")
            .and_then(Value::as_object)
            .map(|map| map.iter().collect())
            .unwrap_or_default();
        dependencies.sort_by(|left, right| left.0.cmp(right.0));
        let modules = self.global_root.join("node_modules");
        Ok(dependencies
            .into_iter()
            .filter_map(|(name, requirement)| {
                if !PackageName::is_valid(name) {
                    return None;
                }
                let directory = JSPaths::package_directory(&modules, name);
                let range = requirement.as_str().unwrap_or_default();
                let version = JSPaths::version(&directory).unwrap_or_else(|| {
                    if range.is_empty() {
                        "desconocida".to_owned()
                    } else {
                        range.to_owned()
                    }
                });
                Some(
                    InstalledPackage::new(
                        name.clone(),
                        version,
                        ProviderId::bun(),
                        PackageKind::GlobalPackage,
                    )
                    .with_location(Some(directory.to_string_lossy().into_owned())),
                )
            })
            .collect())
    }

    fn search(&self, query: &str) -> Result<Vec<RemotePackage>, ProviderFailure> {
        RegistryClient::search(
            query,
            &ProviderId::bun(),
            PackageKind::GlobalPackage,
            &self.locator,
            &self.runner,
        )
    }

    fn details(&self, package: &InstalledPackage) -> Result<PackageDetails, ProviderFailure> {
        Ok(javascript_details(package))
    }

    fn upgrades(&self) -> Result<Vec<PackageUpgrade>, ProviderFailure> {
        Ok(Vec::new())
    }

    fn plan_install(&self, package: &PackageRef) -> Option<PlannedCommand> {
        self.plan(
            &package.name,
            &["add", "--global", "--", &package.name],
            format!("Instalar {} con bun", package.name),
        )
    }

    fn plan_uninstall(&self, package: &InstalledPackage) -> Option<PlannedCommand> {
        self.plan(
            &package.name,
            &["remove", "--global", "--", &package.name],
            format!("Desinstalar {} con bun", package.name),
        )
    }

    fn plan_upgrade(&self, package: Option<&InstalledPackage>) -> Option<PlannedCommand> {
        let bun = self.locator.locate("bun")?;
        let Some(package) = package else {
            return Some(ToolCommand::make(
                bun,
                &["update", "--global"],
                "Actualizar paquetes globales de bun",
            ));
        };
        if !PackageName::is_valid(&package.name) {
            return None;
        }
        Some(ToolCommand::make(
            bun,
            &["update", "--global", "--", &package.name],
            format!("Actualizar {} con bun", package.name),
        ))
    }
}
