//! DNF provider (Fedora, RHEL and derivatives).
//!
//! Reads through `dnf` and `rpm`; every mutation goes through [`Elevation`], so a normal user
//! gets `sudo -n` and root gets the tool directly.

use crate::linux::{
    Elevation, PackageRow, c_locale_env, installed_packages, key_values, read_command,
    strip_architecture, valid_name, web_url,
};
use crate::support::{CommandText, ProviderProbe};
use curlbrew_core::{
    CommandRunning, InstalledPackage, Locating, PackageDetails, PackageKind, PackageName,
    PackageProvider, PackageRef, PackageUpgrade, PlannedCommand, ProviderAvailability,
    ProviderFailure, ProviderId, RemotePackage, SearchText, VersionText,
};
use std::collections::BTreeMap;

/// `dnf repoquery` format: name, epoch-version-release and summary, tab separated.
const REPOQUERY_FORMAT: &str = "%{name}\\t%{evr}\\t%{summary}\\n";
/// `rpm -qa` format: name and version-release, tab separated.
const RPM_FORMAT: &str = "%{NAME}\\t%{VERSION}-%{RELEASE}\\n";
/// `dnf check-update` exits with this code when there is at least one available update.
const CHECK_UPDATE_AVAILABLE: i32 = 100;

/// Fedora/RHEL packages.
pub struct DnfProvider<L: Locating, R: CommandRunning> {
    locator: L,
    runner: R,
    is_root: bool,
}

impl<L: Locating, R: CommandRunning> DnfProvider<L, R> {
    /// Detects whether this process already runs as root.
    pub fn new(locator: L, runner: R) -> Self {
        Self::with_privileges(locator, runner, curlbrew_core::is_effective_root())
    }

    /// Explicit privilege flag, so tests never depend on the real uid.
    pub fn with_privileges(locator: L, runner: R, is_root: bool) -> Self {
        Self {
            locator,
            runner,
            is_root,
        }
    }

    fn binary(&self, name: &str) -> Result<String, ProviderFailure> {
        self.locator.locate(name).ok_or_else(|| {
            ProviderFailure::new(ProviderId::dnf(), format!("{name} no está instalado"))
        })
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
        CommandText::stdout(&result, &ProviderId::dnf())
    }

    /// Name, version and summary rows from `dnf repoquery --userinstalled`.
    fn parse_installed(text: &str) -> Vec<PackageRow> {
        text.lines()
            .filter_map(|line| {
                let mut parts = line.split('\t');
                let name = valid_name(parts.next()?)?;
                Some((
                    name.to_owned(),
                    parts.next().unwrap_or_default().trim().to_owned(),
                    parts.next().unwrap_or_default().trim().to_owned(),
                ))
            })
            .collect()
    }

    /// `<name>.<arch> <available> <repo>` lines from `dnf check-update -q`.
    ///
    /// Header and section lines (`Security:`, `Obsoleting`, `Last metadata expiration check`)
    /// carry no version column and are skipped; the architecture suffix is dropped so the name
    /// matches the installed row.
    fn parse_check_update(text: &str) -> Vec<(String, String)> {
        let mut rows: BTreeMap<String, String> = BTreeMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let mut tokens = line.split_whitespace();
            let Some(qualified) = tokens.next() else {
                continue;
            };
            let Some(available) = tokens.next().filter(|version| {
                version.starts_with(|c: char| c.is_ascii_digit()) && !version.contains(':')
            }) else {
                continue;
            };
            // A real row has three columns and an architecture suffix on the name; the section
            // headers and the metadata banner have neither.
            if !qualified.contains('.') || tokens.next().is_none() {
                continue;
            }
            let Some(name) = valid_name(strip_architecture(qualified)) else {
                continue;
            };
            match rows.get(name) {
                Some(current) if VersionText::compare(available, current).is_gt() => {}
                Some(_) => continue,
                None => {}
            }
            rows.insert(name.to_owned(), available.to_owned());
        }
        rows.into_iter().collect()
    }

    /// Installed version per package, from `rpm -qa`; empty when `rpm` is not installed.
    fn rpm_versions(&self) -> BTreeMap<String, String> {
        let Some(rpm) = self.locator.locate("rpm") else {
            return BTreeMap::new();
        };
        let result = self.runner.collect(&read_command(
            &rpm,
            &["-qa", "--qf", RPM_FORMAT],
            "Paquetes de rpm",
        ));
        if !result.succeeded() {
            return BTreeMap::new();
        }
        let mut versions: BTreeMap<String, String> = BTreeMap::new();
        for line in result.stdout.lines() {
            let Some((name, version)) = line.split_once('\t') else {
                continue;
            };
            let Some(name) = valid_name(name) else {
                continue;
            };
            let version = version.trim();
            match versions.get(name) {
                Some(current) if VersionText::compare(version, current).is_le() => {}
                _ => {
                    versions.insert(name.to_owned(), version.to_owned());
                }
            }
        }
        versions
    }

    /// `<name>.<arch> : <summary>` lines from `dnf search`.
    fn parse_search(text: &str) -> Vec<RemotePackage> {
        text.lines()
            .filter_map(|line| {
                let (qualified, summary) = line.split_once(" : ")?;
                let name = valid_name(strip_architecture(qualified))?;
                Some(RemotePackage::new(
                    name,
                    "",
                    summary.trim(),
                    ProviderId::dnf(),
                    PackageKind::SystemPackage,
                ))
            })
            .collect()
    }

    /// `rpm -qi` fields of the local database (instant and offline).
    fn parse_details(text: &str) -> PackageDetails {
        let fields = key_values(text, &["Summary", "URL"]);
        PackageDetails {
            summary: fields.get("Summary").cloned().unwrap_or_default(),
            homepage: fields.get("URL").and_then(|url| web_url(url)),
            ..PackageDetails::default()
        }
    }
}

impl<L: Locating, R: CommandRunning> PackageProvider for DnfProvider<L, R> {
    fn id(&self) -> ProviderId {
        ProviderId::dnf()
    }

    fn display_name(&self) -> &str {
        "DNF"
    }

    fn availability(&self) -> ProviderAvailability {
        ProviderProbe::availability("dnf", &self.locator, &self.runner, c_locale_env())
    }

    fn installed(&self) -> Result<Vec<InstalledPackage>, ProviderFailure> {
        let dnf = self.binary("dnf")?;
        let text = self.read(
            &dnf,
            &["repoquery", "--userinstalled", "--qf", REPOQUERY_FORMAT],
            "Paquetes instalados (dnf)",
        )?;
        Ok(installed_packages(
            Self::parse_installed(&text),
            &ProviderId::dnf(),
            PackageKind::SystemPackage,
        ))
    }

    /// `dnf check-update` speaks through its exit code: `0` means nothing to do, `100` means
    /// there are updates to parse, anything else is a real failure.
    fn upgrades(&self) -> Result<Vec<PackageUpgrade>, ProviderFailure> {
        let dnf = self.binary("dnf")?;
        let result = self.runner.collect(&read_command(
            &dnf,
            &["check-update", "-q"],
            "Buscar actualizaciones",
        ));
        if let Some(failure) = &result.failure {
            return Err(ProviderFailure::new(ProviderId::dnf(), failure.clone()));
        }
        match result.exit_code {
            Some(0) => Ok(Vec::new()),
            Some(CHECK_UPDATE_AVAILABLE) => {
                let rows = Self::parse_check_update(&result.stdout);
                if rows.is_empty() {
                    return Ok(Vec::new());
                }
                let installed = self.rpm_versions();
                Ok(rows
                    .into_iter()
                    .map(|(name, available)| {
                        let current = installed.get(&name).cloned().unwrap_or_default();
                        PackageUpgrade::new(
                            name,
                            ProviderId::dnf(),
                            PackageKind::SystemPackage,
                            current,
                            available,
                            false,
                        )
                    })
                    .collect())
            }
            _ => Err(ProviderFailure::new(
                ProviderId::dnf(),
                CommandText::failure_message(&result),
            )),
        }
    }

    fn search(&self, query: &str) -> Result<Vec<RemotePackage>, ProviderFailure> {
        let Some(text) = SearchText::normalize(query) else {
            return Err(ProviderFailure::new(
                ProviderId::dnf(),
                "La búsqueda tiene caracteres no válidos",
            ));
        };
        let dnf = self.binary("dnf")?;
        let output = self.read(
            &dnf,
            &["search", "-q", "--", &text],
            format!("Buscar {text} en DNF"),
        )?;
        Ok(Self::parse_search(&output))
    }

    fn details(&self, package: &InstalledPackage) -> Result<PackageDetails, ProviderFailure> {
        if !PackageName::is_valid(&package.name) {
            return Err(ProviderFailure::new(ProviderId::dnf(), "Nombre no válido"));
        }
        let rpm = self.binary("rpm")?;
        let text = self.read(
            &rpm,
            &["-qi", "--", &package.name],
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
        Elevation::plan(
            &self.locator,
            self.is_root,
            "dnf",
            &["install", "-y", "--", &package.name],
            format!("Instalar {} con DNF", package.name),
        )
    }

    fn plan_uninstall(&self, package: &InstalledPackage) -> Option<PlannedCommand> {
        if !PackageName::is_valid(&package.name) {
            return None;
        }
        Elevation::plan(
            &self.locator,
            self.is_root,
            "dnf",
            &["remove", "-y", "--", &package.name],
            format!("Desinstalar {} con DNF", package.name),
        )
    }

    fn plan_upgrade(&self, package: Option<&InstalledPackage>) -> Option<PlannedCommand> {
        let Some(package) = package else {
            return Elevation::plan(
                &self.locator,
                self.is_root,
                "dnf",
                &["upgrade", "-y"],
                "Actualizar los paquetes de DNF",
            );
        };
        if !PackageName::is_valid(&package.name) {
            return None;
        }
        Elevation::plan(
            &self.locator,
            self.is_root,
            "dnf",
            &["upgrade", "-y", "--", &package.name],
            format!("Actualizar {} con DNF", package.name),
        )
    }

    /// One `dnf upgrade` transaction: DNF resolves the whole dependency graph at once, which
    /// keeps the batch consistent with what `dnf check-update` reported.
    fn plan_upgrade_commands(&self, packages: &[InstalledPackage]) -> Vec<PlannedCommand> {
        if packages.is_empty() {
            return Vec::new();
        }
        self.plan_upgrade(None).into_iter().collect()
    }
}
