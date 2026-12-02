//! JSON parsers shared by the npm, pnpm and bun providers.
//!
//! Ports `DependencyJSON`, `JSUpgrades` and `RegistrySearch` from
//! `Sources/CellarProviders/Support.swift`.

use crate::support::JSPaths;
use curlbrew_core::{
    InstalledPackage, PackageKind, PackageName, PackageUpgrade, ProviderFailure, ProviderId,
    RemotePackage,
};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Parses `npm ls --global --json` and `pnpm list --global --json`.
pub struct DependencyJSON;

impl DependencyJSON {
    /// Installed global packages, case-insensitively sorted by name.
    pub fn packages(
        data: &str,
        provider: &ProviderId,
    ) -> Result<Vec<InstalledPackage>, ProviderFailure> {
        let json: Value = serde_json::from_str(data)
            .map_err(|_| ProviderFailure::new(provider.clone(), "JSON de paquetes no válido"))?;
        let mut found: BTreeMap<String, InstalledPackage> = BTreeMap::new();
        match &json {
            Value::Object(object) => take(object, provider, &mut found),
            Value::Array(items) => {
                for item in items {
                    if let Value::Object(object) = item {
                        take(object, provider, &mut found);
                    }
                }
            }
            _ => {
                return Err(ProviderFailure::new(
                    provider.clone(),
                    "JSON de paquetes no reconocido",
                ));
            }
        }
        let mut packages: Vec<InstalledPackage> = found.into_values().collect();
        crate::support::sort_case_insensitive(&mut packages);
        Ok(packages)
    }
}

fn take(
    object: &Map<String, Value>,
    provider: &ProviderId,
    found: &mut BTreeMap<String, InstalledPackage>,
) {
    let modules = object
        .get("path")
        .and_then(Value::as_str)
        .map(|path| std::path::Path::new(path).join("node_modules"));
    let Some(dependencies) = object.get("dependencies").and_then(Value::as_object) else {
        return;
    };
    for (name, spec) in dependencies {
        if !PackageName::is_valid(name) {
            continue;
        }
        let version = version_of(spec);
        let location = modules.as_ref().map(|modules| {
            JSPaths::package_directory(modules, name)
                .to_string_lossy()
                .into_owned()
        });
        let version = if version.is_empty() {
            "desconocida".to_owned()
        } else {
            version
        };
        found.insert(
            name.clone(),
            InstalledPackage::new(
                name.clone(),
                version,
                provider.clone(),
                PackageKind::GlobalPackage,
            )
            .with_location(location),
        );
    }
}

fn version_of(value: &Value) -> String {
    if let Some(object) = value.as_object()
        && let Some(version) = object.get("version").and_then(Value::as_str)
    {
        return version.to_owned();
    }
    value.as_str().map(ToOwned::to_owned).unwrap_or_default()
}

/// Parses `npm outdated --global --json` and `pnpm outdated --global --json`.
pub struct JSUpgrades;

impl JSUpgrades {
    /// Upgrades present in either the object (`{name: spec}`) or array shape npm and pnpm emit.
    pub fn parse(
        data: &str,
        provider: &ProviderId,
    ) -> Result<Vec<PackageUpgrade>, ProviderFailure> {
        let json: Value = serde_json::from_str(data).map_err(|_| {
            ProviderFailure::new(provider.clone(), "JSON de actualizaciones no válido")
        })?;
        match &json {
            Value::Array(items) => {
                let mut upgrades: Vec<PackageUpgrade> = items
                    .iter()
                    .filter_map(Value::as_object)
                    .filter_map(|object| make(name_in(object), object, provider))
                    .collect();
                upgrades.sort_by(|left, right| left.name.cmp(&right.name));
                Ok(upgrades)
            }
            Value::Object(object) => {
                // A single package spec (`npm outdated` for one package) is not a collection.
                if object.contains_key("current") || object.contains_key("latest") {
                    return Ok(Vec::new());
                }
                let mut upgrades: Vec<PackageUpgrade> = object
                    .iter()
                    .filter_map(|(name, value)| {
                        value
                            .as_object()
                            .and_then(|spec| make(Some(name.as_str()), spec, provider))
                    })
                    .collect();
                upgrades.sort_by(|left, right| left.name.cmp(&right.name));
                Ok(upgrades)
            }
            _ => Err(ProviderFailure::new(
                provider.clone(),
                "JSON de actualizaciones no reconocido",
            )),
        }
    }
}

fn name_in(object: &Map<String, Value>) -> Option<&str> {
    object
        .get("packageName")
        .and_then(Value::as_str)
        .or_else(|| object.get("pkgName").and_then(Value::as_str))
        .or_else(|| object.get("name").and_then(Value::as_str))
}

fn make(
    name: Option<&str>,
    object: &Map<String, Value>,
    provider: &ProviderId,
) -> Option<PackageUpgrade> {
    let name = name?;
    if !PackageName::is_valid(name) {
        return None;
    }
    let current = object
        .get("current")
        .and_then(Value::as_str)
        .or_else(|| object.get("installed").and_then(Value::as_str))
        .unwrap_or_default();
    let latest = object
        .get("latest")
        .and_then(Value::as_str)
        .or_else(|| object.get("wanted").and_then(Value::as_str))
        .unwrap_or_default();
    if latest.is_empty() || latest == current {
        return None;
    }
    Some(PackageUpgrade::new(
        name,
        provider.clone(),
        PackageKind::GlobalPackage,
        current,
        latest,
        false,
    ))
}

/// Parses the npm registry search response used by `npm`, `pnpm` and `bun`.
pub struct RegistrySearch;

impl RegistrySearch {
    /// Remote candidates ordered as the registry returned them.
    pub fn parse(
        data: &str,
        provider: &ProviderId,
        kind: PackageKind,
    ) -> Result<Vec<RemotePackage>, ProviderFailure> {
        let json: Value = serde_json::from_str(data)
            .map_err(|_| ProviderFailure::new(provider.clone(), "La búsqueda no devolvió JSON"))?;
        let Some(objects) = json
            .as_object()
            .and_then(|root| root.get("objects"))
            .and_then(Value::as_array)
        else {
            return Err(ProviderFailure::new(
                provider.clone(),
                "Respuesta de búsqueda no reconocida",
            ));
        };
        Ok(objects
            .iter()
            .filter_map(|item| {
                let package = item.as_object()?.get("package")?.as_object()?;
                let name = package.get("name").and_then(Value::as_str)?;
                if !PackageName::is_valid(name) {
                    return None;
                }
                Some(RemotePackage::new(
                    name,
                    package
                        .get("version")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                    package
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                    provider.clone(),
                    kind,
                ))
            })
            .collect())
    }
}
