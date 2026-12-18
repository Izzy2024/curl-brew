//! Cargo provider.
//!
//! Lists binaries installed with `cargo install`, searches crates.io through `curl` and checks
//! upgrades through the official sparse index. Local and git installs are never sent to
//! crates.io nor planned for upgrade by crate name, avoiding dependency confusion.

use crate::support::{CommandJSON, CommandText, ProviderProbe, ToolCommand};
use curlbrew_core::{
    CommandRunning, InstalledPackage, Locating, PackageDetails, PackageKind, PackageName,
    PackageProvider, PackageRef, PackageUpgrade, PlannedCommand, ProviderAvailability,
    ProviderFailure, ProviderId, RemotePackage, SearchText, VersionText,
};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const USER_AGENT: &str = "curlbrew (https://github.com/Izzy2024/curl-brew)";

/// Crates installed with `cargo install`.
pub struct CargoProvider<L: Locating, R: CommandRunning> {
    locator: L,
    runner: R,
    cargo_home: PathBuf,
}

impl<L: Locating, R: CommandRunning> CargoProvider<L, R> {
    /// Uses `CARGO_HOME` when set and non-empty, else `$HOME/.cargo`.
    pub fn new(locator: L, runner: R) -> Self {
        let cargo_home = std::env::var_os("CARGO_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let home = std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from);
                home.join(".cargo")
            });
        Self::with_cargo_home(locator, runner, cargo_home)
    }

    /// Uses an explicit cargo home, so tests never touch the real home directory.
    pub fn with_cargo_home(locator: L, runner: R, cargo_home: impl Into<PathBuf>) -> Self {
        Self {
            locator,
            runner,
            cargo_home: cargo_home.into(),
        }
    }

    /// Sparse-index path for a crates.io crate name.
    pub fn sparse_index_url(name: &str) -> Option<String> {
        if !PackageName::is_valid(name) {
            return None;
        }
        if !name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
        {
            return None;
        }
        let lower = name.to_ascii_lowercase();
        let prefix = match lower.len() {
            1 => format!("1/{lower}"),
            2 => format!("2/{lower}"),
            3 => format!("3/{}/{}", &lower[..1], lower),
            _ => format!("{}/{}/{}", &lower[..2], &lower[2..4], lower),
        };
        Some(format!("https://index.crates.io/{prefix}"))
    }

    fn binary(&self) -> Result<String, ProviderFailure> {
        self.locator.locate("cargo").ok_or_else(|| {
            ProviderFailure::new(ProviderId::cargo(), "Cargo no está instalado")
        })
    }

    fn curl(&self) -> Result<String, ProviderFailure> {
        self.locator
            .locate("curl")
            .ok_or_else(|| ProviderFailure::new(ProviderId::cargo(), "curl no está instalado"))
    }

    fn plan(&self, name: &str, arguments: &[&str], summary: String) -> Option<PlannedCommand> {
        if !PackageName::is_valid(name) {
            return None;
        }
        let cargo = self.locator.locate("cargo")?;
        Some(ToolCommand::make(cargo, arguments, summary))
    }

    fn parse_install_list(&self, text: &str) -> Vec<InstalledPackage> {
        let mut packages: Vec<CargoInstallEntry> = Vec::new();
        let mut current: Option<CargoInstallEntry> = None;

        for raw in text.lines() {
            let indented = raw.starts_with(' ') || raw.starts_with('\t');
            if raw.trim().is_empty() {
                continue;
            }
            if indented {
                if let Some(entry) = current.as_mut() {
                    let binary = raw.trim();
                    if !binary.is_empty() {
                        entry.binaries.push(binary.to_owned());
                    }
                }
                continue;
            }
            if let Some(entry) = current.take() {
                packages.push(entry);
            }
            if let Some((name, version, source)) = parse_header(raw) {
                current = Some(CargoInstallEntry {
                    name,
                    version,
                    source,
                    binaries: Vec::new(),
                });
            }
        }
        if let Some(entry) = current {
            packages.push(entry);
        }

        let mut installed: Vec<InstalledPackage> = packages
            .into_iter()
            .map(|entry| {
                let summary = install_summary(entry.source.as_deref(), &entry.binaries);
                let location =
                    resolve_location(&self.cargo_home, &entry.binaries, entry.source.as_deref());
                InstalledPackage::new(
                    entry.name,
                    entry.version,
                    ProviderId::cargo(),
                    PackageKind::Tool,
                )
                .with_summary(summary)
                .with_location(location)
            })
            .collect();
        installed.sort_by(|left, right| left.name.cmp(&right.name));
        installed
    }

    fn registry_details(
        &self,
        package: &InstalledPackage,
    ) -> Result<PackageDetails, ProviderFailure> {
        if !PackageName::is_valid(&package.name)
            || !package
                .name
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
        {
            return Err(ProviderFailure::new(
                ProviderId::cargo(),
                "Nombre no válido",
            ));
        }
        let curl = self.curl()?;
        let url = format!("https://crates.io/api/v1/crates/{}", package.name);
        let result = self.runner.collect(&ToolCommand::make(
            curl,
            &[
                "-fsSL",
                "--max-time",
                "20",
                "-A",
                USER_AGENT,
                &url,
            ],
            format!("Ficha de {}", package.name),
        ));
        let data = CommandJSON::data(&result, &ProviderId::cargo(), false)?;
        let json: Value = serde_json::from_str(&data)
            .map_err(|_| ProviderFailure::new(ProviderId::cargo(), "Ficha de crates.io no válida"))?;
        let info = json.get("crate").and_then(Value::as_object);
        let summary = info
            .and_then(|object| object.get("description"))
            .and_then(Value::as_str)
            .filter(|description| !description.trim().is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| package.summary.clone());
        let homepage = info
            .and_then(|object| {
                object
                    .get("homepage")
                    .and_then(Value::as_str)
                    .filter(|homepage| !homepage.is_empty())
                    .or_else(|| {
                        object
                            .get("repository")
                            .and_then(Value::as_str)
                            .filter(|repository| !repository.is_empty())
                    })
            })
            .filter(|candidate| {
                candidate.starts_with("https://") || candidate.starts_with("http://")
            })
            .map(ToOwned::to_owned);
        Ok(PackageDetails {
            summary,
            homepage,
            location: package.location.clone(),
            dependencies: Vec::new(),
            pinned: false,
        })
    }
}

struct CargoInstallEntry {
    name: String,
    version: String,
    source: Option<String>,
    binaries: Vec<String>,
}

fn parse_header(line: &str) -> Option<(String, String, Option<String>)> {
    let body = line.trim().strip_suffix(':')?;
    let (name, rest) = body.split_once(" v")?;
    if !PackageName::is_valid(name) {
        return None;
    }
    let (version, source) = if let Some(open) = rest.find(" (") {
        let version = rest[..open].trim();
        let source = rest[open + 2..].trim().strip_suffix(')')?.trim();
        (version, Some(source.to_owned()))
    } else {
        (rest.trim(), None)
    };
    if version.is_empty() {
        return None;
    }
    Some((name.to_owned(), version.to_owned(), source))
}

fn install_summary(source: Option<&str>, binaries: &[String]) -> String {
    let binaries_text = if binaries.is_empty() {
        String::new()
    } else {
        format!("Binarios: {}", binaries.join(", "))
    };
    match source {
        Some(source) if !binaries.is_empty() => format!("Origen: {source} · {binaries_text}"),
        Some(source) => format!("Origen: {source}"),
        None => binaries_text,
    }
}

fn resolve_location(
    cargo_home: &Path,
    binaries: &[String],
    source: Option<&str>,
) -> Option<String> {
    if let Some(first) = binaries.first() {
        let candidate = cargo_home.join("bin").join(first);
        if candidate.exists() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    if let Some(source) = source
        && source.starts_with('/')
    {
        let path = Path::new(source);
        if path.exists() {
            return Some(source.to_owned());
        }
    }
    None
}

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

impl<L: Locating, R: CommandRunning> PackageProvider for CargoProvider<L, R> {
    fn id(&self) -> ProviderId {
        ProviderId::cargo()
    }

    fn display_name(&self) -> &str {
        "cargo"
    }

    fn availability(&self) -> ProviderAvailability {
        ProviderProbe::availability("cargo", &self.locator, &self.runner, BTreeMap::new())
    }

    fn installed(&self) -> Result<Vec<InstalledPackage>, ProviderFailure> {
        let cargo = self.binary()?;
        let result = self.runner.collect(&ToolCommand::make(
            cargo,
            &["install", "--list"],
            "Binarios instalados con cargo",
        ));
        let text = CommandText::stdout(&result, &ProviderId::cargo())?;
        Ok(self.parse_install_list(&text))
    }

    fn search(&self, query: &str) -> Result<Vec<RemotePackage>, ProviderFailure> {
        let Some(text) = SearchText::normalize(query) else {
            return Err(ProviderFailure::new(
                ProviderId::cargo(),
                "La búsqueda tiene caracteres no válidos",
            ));
        };
        let curl = self.curl()?;
        let url = format!(
            "https://crates.io/api/v1/crates?q={}&per_page=15",
            percent_encode(&text)
        );
        let result = self.runner.collect(&ToolCommand::make(
            curl,
            &[
                "-fsSL",
                "--max-time",
                "20",
                "-A",
                USER_AGENT,
                &url,
            ],
            format!("Buscar {text} en crates.io"),
        ));
        let data = CommandJSON::data(&result, &ProviderId::cargo(), false)?;
        let json: Value = serde_json::from_str(&data)
            .map_err(|_| ProviderFailure::new(ProviderId::cargo(), "La búsqueda no devolvió JSON"))?;
        let Some(crates) = json.get("crates").and_then(Value::as_array) else {
            return Err(ProviderFailure::new(
                ProviderId::cargo(),
                "Respuesta de búsqueda no reconocida",
            ));
        };
        Ok(crates
            .iter()
            .filter_map(|item| {
                let name = item.get("name").and_then(Value::as_str)?;
                if !PackageName::is_valid(name) {
                    return None;
                }
                let version = ["max_stable_version", "max_version", "newest_version"]
                    .iter()
                    .filter_map(|key| item.get(*key).and_then(Value::as_str))
                    .find(|version| !version.is_empty())
                    .unwrap_or_default();
                let summary = item
                    .get("description")
                    .and_then(Value::as_str)
                    .map(|description| {
                        description
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .unwrap_or_default();
                Some(RemotePackage::new(
                    name,
                    version,
                    summary,
                    ProviderId::cargo(),
                    PackageKind::Tool,
                ))
            })
            .collect())
    }

    fn details(&self, package: &InstalledPackage) -> Result<PackageDetails, ProviderFailure> {
        if let Some(rest) = package.summary.strip_prefix("Origen: ") {
            let source = rest
                .split(" · ")
                .next()
                .unwrap_or_default()
                .trim();
            let normalized = source.strip_prefix("git+").unwrap_or(source);
            let homepage = if normalized.starts_with("https://") || normalized.starts_with("http://")
            {
                Some(normalized.to_owned())
            } else {
                None
            };
            return Ok(PackageDetails {
                summary: package.summary.clone(),
                homepage,
                location: package.location.clone(),
                dependencies: Vec::new(),
                pinned: false,
            });
        }
        self.registry_details(package)
    }

    fn upgrades(&self) -> Result<Vec<PackageUpgrade>, ProviderFailure> {
        let installed = self.installed()?;
        if installed.is_empty() {
            return Ok(Vec::new());
        }
        let curl = self.curl()?;
        let mut upgrades = Vec::new();
        for package in &installed {
            if package.summary.starts_with("Origen: ") {
                continue;
            }
            let installed_is_stable = !package.version.contains('-');
            let Some(url) = Self::sparse_index_url(&package.name) else {
                continue;
            };
            let result = self.runner.collect(&ToolCommand::make(
                &curl,
                &["-fsSL", "--max-time", "15", &url],
                format!("Versiones de {} en el índice sparse", package.name),
            ));
            if !result.succeeded() {
                continue;
            }
            let mut best: Option<String> = None;
            for line in result.stdout.lines() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let Ok(value) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                if value.get("yanked").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                let Some(version) = value.get("vers").and_then(Value::as_str) else {
                    continue;
                };
                if version.is_empty() {
                    continue;
                }
                if installed_is_stable && version.contains('-') {
                    continue;
                }
                let replace = match &best {
                    Some(current) => VersionText::compare(version, current) == Ordering::Greater,
                    None => true,
                };
                if replace {
                    best = Some(version.to_owned());
                }
            }
            if let Some(best) = best
                && VersionText::compare(&best, &package.version) == Ordering::Greater
            {
                upgrades.push(PackageUpgrade::new(
                    package.name.clone(),
                    ProviderId::cargo(),
                    PackageKind::Tool,
                    package.version.clone(),
                    best,
                    false,
                ));
            }
        }
        Ok(upgrades)
    }

    fn plan_install(&self, package: &PackageRef) -> Option<PlannedCommand> {
        self.plan(
            &package.name,
            &["install", "--locked", "--", &package.name],
            format!("Instalar {} con cargo", package.name),
        )
    }

    fn plan_uninstall(&self, package: &InstalledPackage) -> Option<PlannedCommand> {
        self.plan(
            &package.name,
            &["uninstall", "--", &package.name],
            format!("Desinstalar {} con cargo", package.name),
        )
    }

    fn plan_upgrade(&self, package: Option<&InstalledPackage>) -> Option<PlannedCommand> {
        let package = package?;
        if package.summary.starts_with("Origen: ") {
            return None;
        }
        self.plan(
            &package.name,
            &["install", "--locked", "--", &package.name],
            format!("Actualizar {} con cargo", package.name),
        )
    }
}
