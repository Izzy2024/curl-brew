//! Flatpak provider (application sandboxes, no root required).
//!
//! Flatpak installs per user or per system through a polkit dialog owned by the session, so no
//! plan here is ever wrapped in `sudo`: adding `-n` would make a system-wide install fail for a
//! user who can perfectly well approve it.

use crate::linux::{c_locale_env, read_command, valid_name};
use crate::support::{CommandText, ProviderProbe, ToolCommand};
use curlbrew_core::{
    CommandRunning, InstalledPackage, Locating, PackageDetails, PackageKind, PackageName,
    PackageProvider, PackageRef, PackageUpgrade, PlannedCommand, ProviderAvailability,
    ProviderFailure, ProviderId, RemotePackage, SearchText,
};
use std::collections::BTreeMap;

/// `flatpak list --app --columns=application,version,description,installation`.
const LIST_COLUMNS: &str = "application,version,description,installation";
/// `flatpak remote-ls --updates --app --columns=application,version`.
const UPDATE_COLUMNS: &str = "application,version";
/// The remote a new application is installed from.
const DEFAULT_REMOTE: &str = "flathub";

/// Flatpak applications.
pub struct FlatpakProvider<L: Locating, R: CommandRunning> {
    locator: L,
    runner: R,
}

impl<L: Locating, R: CommandRunning> FlatpakProvider<L, R> {
    pub fn new(locator: L, runner: R) -> Self {
        Self { locator, runner }
    }

    fn binary(&self) -> Result<String, ProviderFailure> {
        self.locator
            .locate("flatpak")
            .ok_or_else(|| ProviderFailure::new(ProviderId::flatpak(), "flatpak no está instalado"))
    }

    fn read(
        &self,
        binary: &str,
        arguments: &[&str],
        summary: impl Into<String>,
    ) -> Result<String, ProviderFailure> {
        let result = self
            .runner
            .collect(&read_command(binary, arguments, summary));
        CommandText::stdout(&result, &ProviderId::flatpak())
    }

    /// `application, version, description, installation` rows from `flatpak list`.
    ///
    /// The fourth column is `user` or `system`, which is exactly what decides between a
    /// `--user` and a system-wide plan later on.
    fn parse_installed(text: &str) -> Vec<InstalledPackage> {
        let mut packages: Vec<InstalledPackage> = text
            .lines()
            .filter_map(|line| {
                let mut columns = line.split('\t');
                let name = valid_name(columns.next()?)?;
                let version = columns.next().unwrap_or_default().trim();
                let summary = columns.next().unwrap_or_default().trim();
                let installation = columns.next().unwrap_or_default().trim();
                let location = (!installation.is_empty()).then(|| installation.to_owned());
                Some(
                    InstalledPackage::new(
                        name,
                        if version.is_empty() { "" } else { version },
                        ProviderId::flatpak(),
                        PackageKind::Flatpak,
                    )
                    .with_summary(summary)
                    .with_location(location),
                )
            })
            .collect();
        packages.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.name.cmp(&right.name))
        });
        packages
    }

    /// `application, version` rows from `flatpak remote-ls --updates`, joined with the installed
    /// rows so each upgrade can carry both versions.
    fn parse_upgrades(text: &str, installed: &BTreeMap<String, String>) -> Vec<PackageUpgrade> {
        let mut upgrades: Vec<PackageUpgrade> = Vec::new();
        for line in text.lines() {
            let mut columns = line.split('\t');
            let Some(name) = columns.next().and_then(valid_name) else {
                continue;
            };
            let available = columns.next().unwrap_or_default().trim();
            let current = installed.get(name).cloned().unwrap_or_default();
            if available.is_empty() || available == current {
                continue;
            }
            upgrades.push(PackageUpgrade::new(
                name,
                ProviderId::flatpak(),
                PackageKind::Flatpak,
                current,
                available,
                false,
            ));
        }
        upgrades.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.name.cmp(&right.name))
        });
        upgrades.dedup_by(|left, right| left.name == right.name);
        upgrades
    }

    /// `application, version, description` rows from `flatpak search`.
    fn parse_search(text: &str) -> Vec<RemotePackage> {
        text.lines()
            .filter_map(|line| {
                let mut columns = line.split('\t');
                let name = valid_name(columns.next()?)?;
                let version = columns.next().unwrap_or_default().trim();
                let summary = columns.next().unwrap_or_default().trim();
                Some(RemotePackage::new(
                    name,
                    version,
                    summary,
                    ProviderId::flatpak(),
                    PackageKind::Flatpak,
                ))
            })
            .collect()
    }

    /// `flatpak info` fields plus the description paragraph it prints at the end.
    fn parse_details(text: &str) -> PackageDetails {
        let mut fields: BTreeMap<String, String> = BTreeMap::new();
        let mut description: Vec<String> = Vec::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            match trimmed.split_once(':') {
                Some((key, value)) if is_field_key(key.trim()) => {
                    fields.insert(key.trim().to_owned(), value.trim().to_owned());
                }
                _ => description.push(trimmed.to_owned()),
            }
        }
        // The description is the readable summary; `ID` and then `origin · ref` keep the row
        // informative when an application ships none.
        let description = description.join(" ");
        let description = description.trim();
        let summary = if !description.is_empty() {
            description.to_owned()
        } else {
            fields
                .get("ID")
                .cloned()
                .or_else(|| {
                    Some(format!(
                        "{} · {}",
                        fields.get("Origin")?,
                        fields.get("Ref")?
                    ))
                })
                .unwrap_or_default()
        };
        PackageDetails {
            summary,
            location: fields.get("Installation").cloned(),
            ..PackageDetails::default()
        }
    }

    /// PTY-backed plan without elevation: flatpak asks polkit, not `sudo`.
    fn plan(&self, arguments: &[&str], summary: String) -> Option<PlannedCommand> {
        let flatpak = self.locator.locate("flatpak")?;
        Some(ToolCommand::build(
            flatpak,
            arguments,
            summary,
            BTreeMap::new(),
            true,
        ))
    }
}

/// `true` for the `Key: value` lines `flatpak info` prints (`Ref`, `ID`, `Origin`, …).
fn is_field_key(key: &str) -> bool {
    !key.is_empty()
        && key.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '-')
}

impl<L: Locating, R: CommandRunning> PackageProvider for FlatpakProvider<L, R> {
    fn id(&self) -> ProviderId {
        ProviderId::flatpak()
    }

    fn display_name(&self) -> &str {
        "Flatpak"
    }

    fn availability(&self) -> ProviderAvailability {
        ProviderProbe::availability("flatpak", &self.locator, &self.runner, c_locale_env())
    }

    fn installed(&self) -> Result<Vec<InstalledPackage>, ProviderFailure> {
        let flatpak = self.binary()?;
        let text = self.read(
            &flatpak,
            &["list", "--app", "--columns", LIST_COLUMNS],
            "Aplicaciones de Flatpak",
        )?;
        Ok(Self::parse_installed(&text))
    }

    fn upgrades(&self) -> Result<Vec<PackageUpgrade>, ProviderFailure> {
        let flatpak = self.binary()?;
        let installed: BTreeMap<String, String> = match self.installed() {
            Ok(packages) => packages
                .into_iter()
                .map(|package| (package.name, package.version))
                .collect(),
            // A listing failure must not swallow the updates we can still read.
            Err(_) => BTreeMap::new(),
        };
        let text = self.read(
            &flatpak,
            &[
                "remote-ls",
                "--updates",
                "--app",
                "--columns",
                UPDATE_COLUMNS,
            ],
            "Actualizaciones de Flatpak",
        )?;
        Ok(Self::parse_upgrades(&text, &installed))
    }

    fn search(&self, query: &str) -> Result<Vec<RemotePackage>, ProviderFailure> {
        let Some(text) = SearchText::normalize(query) else {
            return Err(ProviderFailure::new(
                ProviderId::flatpak(),
                "La búsqueda tiene caracteres no válidos",
            ));
        };
        // `--columns` takes no `--` separator, so a query that starts with `-` would be read as
        // another flag; it is refused instead of being passed on.
        if text.starts_with('-') {
            return Err(ProviderFailure::new(
                ProviderId::flatpak(),
                "La búsqueda no puede empezar por «-»",
            ));
        }
        let flatpak = self.binary()?;
        let output = self.read(
            &flatpak,
            &[
                "search",
                "--columns",
                "application,version,description",
                &text,
            ],
            format!("Buscar {text} en Flatpak"),
        )?;
        Ok(Self::parse_search(&output))
    }

    fn details(&self, package: &InstalledPackage) -> Result<PackageDetails, ProviderFailure> {
        if !PackageName::is_valid(&package.name) {
            return Err(ProviderFailure::new(
                ProviderId::flatpak(),
                "Nombre no válido",
            ));
        }
        let flatpak = self.binary()?;
        let text = self.read(
            &flatpak,
            &["info", &package.name],
            format!("Ficha de {}", package.name),
        )?;
        let mut details = Self::parse_details(&text);
        if details.location.is_none() {
            details.location = package.location.clone();
        }
        Ok(details)
    }

    fn plan_install(&self, package: &PackageRef) -> Option<PlannedCommand> {
        if !PackageName::is_valid(&package.name) {
            return None;
        }
        self.plan(
            &["install", "--user", "-y", DEFAULT_REMOTE, &package.name],
            format!("Instalar {} con Flatpak", package.name),
        )
    }

    fn plan_uninstall(&self, package: &InstalledPackage) -> Option<PlannedCommand> {
        if !PackageName::is_valid(&package.name) {
            return None;
        }
        let user = package.location.as_deref() == Some("user");
        let arguments: Vec<&str> = if user {
            vec!["uninstall", "--user", "-y", &package.name]
        } else {
            vec!["uninstall", "-y", &package.name]
        };
        self.plan(
            &arguments,
            format!("Desinstalar {} con Flatpak", package.name),
        )
    }

    fn plan_upgrade(&self, package: Option<&InstalledPackage>) -> Option<PlannedCommand> {
        let Some(package) = package else {
            return self.plan(
                &["update", "-y"],
                "Actualizar las aplicaciones de Flatpak".to_owned(),
            );
        };
        if !PackageName::is_valid(&package.name) {
            return None;
        }
        let user = package.location.as_deref() == Some("user");
        let arguments: Vec<&str> = if user {
            vec!["update", "--user", "-y", &package.name]
        } else {
            vec!["update", "-y", &package.name]
        };
        self.plan(
            &arguments,
            format!("Actualizar {} con Flatpak", package.name),
        )
    }

    /// One `flatpak update` transaction: flatpak resolves and downloads the batch together.
    fn plan_upgrade_commands(&self, packages: &[InstalledPackage]) -> Vec<PlannedCommand> {
        if packages.is_empty() {
            return Vec::new();
        }
        self.plan_upgrade(None).into_iter().collect()
    }
}
