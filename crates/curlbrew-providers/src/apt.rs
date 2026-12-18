//! APT provider (Debian, Ubuntu and derivatives).
//!
//! Reads through `dpkg-query`, `apt` and `apt-cache`; every mutation goes through
//! [`Elevation`], so a normal user gets `sudo -n` and root gets the tool directly.

use crate::linux::{
    Elevation, PackageRow, c_locale_env, dependency_name, installed_packages, key_values,
    read_command, valid_name, web_url,
};
use crate::support::{CommandText, ProviderProbe};
use curlbrew_core::{
    CommandRunning, InstalledPackage, Locating, PackageDetails, PackageKind, PackageName,
    PackageProvider, PackageRef, PackageUpgrade, PlannedCommand, ProviderAvailability,
    ProviderFailure, ProviderId, RemotePackage, SearchText,
};
use std::collections::{BTreeMap, HashSet};

/// `dpkg-query` format: name, version and one-line summary, tab separated.
///
/// `\t` and `\n` are escapes for `dpkg-query` itself, not for Rust, so the argument reaches the
/// child as the literal two-character sequences it expects.
const DPKG_FORMAT: &str = "-f=${Package}\\t${Version}\\t${binary:Summary}\\n";

/// Maximum number of `apt-cache search` rows kept.
const SEARCH_LIMIT: usize = 50;

/// Debian/Ubuntu packages.
pub struct AptProvider<L: Locating, R: CommandRunning> {
    locator: L,
    runner: R,
    is_root: bool,
}

impl<L: Locating, R: CommandRunning> AptProvider<L, R> {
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
            ProviderFailure::new(ProviderId::apt(), format!("{name} no está instalado"))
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
        CommandText::stdout(&result, &ProviderId::apt())
    }

    /// Packages `apt-mark` reports as manually installed, or `None` when `apt-mark` is missing
    /// (the inventory then shows every `dpkg` row, which is a superset and never a lie).
    fn manual_packages(&self) -> Result<Option<HashSet<String>>, ProviderFailure> {
        let Some(apt_mark) = self.locator.locate("apt-mark") else {
            return Ok(None);
        };
        let text = self.read(
            &apt_mark,
            &["showmanual"],
            "Paquetes instalados manualmente",
        )?;
        Ok(Some(
            text.lines()
                .filter_map(|line| valid_name(line).map(ToOwned::to_owned))
                .collect(),
        ))
    }

    /// One `(name, version, summary)` row per `dpkg-query` line.
    ///
    /// Names carrying an architecture qualifier (`libc6:i386`) are dropped: `:` is not part of
    /// the accepted name alphabet, and the unqualified row for the same package is already here.
    fn parse_installed(text: &str, manual: Option<&HashSet<String>>) -> Vec<PackageRow> {
        text.lines()
            .filter_map(|line| {
                let mut parts = line.split('\t');
                let name = valid_name(parts.next()?)?;
                if manual.is_some_and(|manual| !manual.contains(name)) {
                    return None;
                }
                Some((
                    name.to_owned(),
                    parts.next().unwrap_or_default().trim().to_owned(),
                    parts.next().unwrap_or_default().trim().to_owned(),
                ))
            })
            .collect()
    }

    /// `<name>/<suite> <available> <arch> [upgradable from: <installed>]`.
    fn parse_upgrades(text: &str) -> Vec<PackageUpgrade> {
        let mut upgrades: BTreeMap<String, PackageUpgrade> = BTreeMap::new();
        for line in text.lines() {
            let line = line.trim();
            // `apt list` always prints a `Listing...` banner first.
            if line.is_empty() || line.starts_with("Listing") {
                continue;
            }
            let mut tokens = line.split_whitespace();
            let Some(qualified) = tokens.next() else {
                continue;
            };
            let Some(name) = qualified.split('/').next().and_then(valid_name) else {
                continue;
            };
            let Some(available) = tokens.next().filter(|version| !version.is_empty()) else {
                continue;
            };
            let rest: Vec<&str> = tokens.collect();
            let installed = rest
                .iter()
                .position(|token| *token == "from:")
                .and_then(|index| rest.get(index + 1))
                .map(|version| version.trim_end_matches(']'))
                .unwrap_or_default();
            upgrades.insert(
                name.to_owned(),
                PackageUpgrade::new(
                    name,
                    ProviderId::apt(),
                    PackageKind::SystemPackage,
                    installed,
                    available,
                    false,
                ),
            );
        }
        upgrades.into_values().collect()
    }

    /// `<name> - <summary>`, capped at [`SEARCH_LIMIT`] rows.
    fn parse_search(text: &str) -> Vec<RemotePackage> {
        text.lines()
            .filter_map(|line| {
                let (name, summary) = line.split_once(" - ")?;
                let name = valid_name(name)?;
                Some(RemotePackage::new(
                    name,
                    "",
                    summary.trim(),
                    ProviderId::apt(),
                    PackageKind::SystemPackage,
                ))
            })
            .take(SEARCH_LIMIT)
            .collect()
    }

    /// `apt-cache show` paragraphs: description, homepage and dependencies of the first one.
    fn parse_details(text: &str) -> PackageDetails {
        let paragraph = text.split("\n\n").next().unwrap_or_default();
        let fields = key_values(
            paragraph,
            &["Description", "Description-en", "Homepage", "Depends"],
        );
        let dependencies = fields
            .get("Depends")
            .map(|value| {
                value
                    .split(',')
                    .filter_map(dependency_name)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        PackageDetails {
            summary: fields
                .get("Description-en")
                .or_else(|| fields.get("Description"))
                .cloned()
                .unwrap_or_default(),
            homepage: fields.get("Homepage").and_then(|url| web_url(url)),
            dependencies,
            ..PackageDetails::default()
        }
    }
}

impl<L: Locating, R: CommandRunning> PackageProvider for AptProvider<L, R> {
    fn id(&self) -> ProviderId {
        ProviderId::apt()
    }

    fn display_name(&self) -> &str {
        "APT"
    }

    fn availability(&self) -> ProviderAvailability {
        ProviderProbe::availability("apt", &self.locator, &self.runner, c_locale_env())
    }

    fn installed(&self) -> Result<Vec<InstalledPackage>, ProviderFailure> {
        // `apt` must be present: without it none of the plans below can run, so a `dpkg` database
        // on its own would advertise a provider that cannot install anything.
        let _apt = self.binary("apt")?;
        let dpkg = self.binary("dpkg-query")?;
        let manual = self.manual_packages()?;
        let text = self.read(
            &dpkg,
            &["-W", DPKG_FORMAT],
            "Paquetes instalados (dpkg-query)",
        )?;
        Ok(installed_packages(
            Self::parse_installed(&text, manual.as_ref()),
            &ProviderId::apt(),
            PackageKind::SystemPackage,
        ))
    }

    fn upgrades(&self) -> Result<Vec<PackageUpgrade>, ProviderFailure> {
        let apt = self.binary("apt")?;
        let text = self.read(&apt, &["list", "--upgradable"], "Paquetes actualizables")?;
        Ok(Self::parse_upgrades(&text))
    }

    fn search(&self, query: &str) -> Result<Vec<RemotePackage>, ProviderFailure> {
        let Some(text) = SearchText::normalize(query) else {
            return Err(ProviderFailure::new(
                ProviderId::apt(),
                "La búsqueda tiene caracteres no válidos",
            ));
        };
        let apt_cache = self.binary("apt-cache")?;
        let output = self.read(
            &apt_cache,
            &["search", "--", &text],
            format!("Buscar {text} en APT"),
        )?;
        Ok(Self::parse_search(&output))
    }

    fn details(&self, package: &InstalledPackage) -> Result<PackageDetails, ProviderFailure> {
        if !PackageName::is_valid(&package.name) {
            return Err(ProviderFailure::new(ProviderId::apt(), "Nombre no válido"));
        }
        let apt_cache = self.binary("apt-cache")?;
        let text = self.read(
            &apt_cache,
            &["show", "--", &package.name],
            format!("Ficha de {}", package.name),
        )?;
        let mut details = Self::parse_details(&text);
        // APT has no installation prefix of its own; the inventory row's location is kept.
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
            "apt",
            &["install", "-y", "--", &package.name],
            format!("Instalar {} con APT", package.name),
        )
    }

    fn plan_uninstall(&self, package: &InstalledPackage) -> Option<PlannedCommand> {
        if !PackageName::is_valid(&package.name) {
            return None;
        }
        Elevation::plan(
            &self.locator,
            self.is_root,
            "apt",
            &["remove", "-y", "--", &package.name],
            format!("Desinstalar {} con APT", package.name),
        )
    }

    fn plan_upgrade(&self, package: Option<&InstalledPackage>) -> Option<PlannedCommand> {
        let Some(package) = package else {
            return Elevation::plan(
                &self.locator,
                self.is_root,
                "apt",
                &["upgrade", "-y"],
                "Actualizar los paquetes de APT",
            );
        };
        if !PackageName::is_valid(&package.name) {
            return None;
        }
        Elevation::plan(
            &self.locator,
            self.is_root,
            "apt",
            &["install", "--only-upgrade", "-y", "--", &package.name],
            format!("Actualizar {} con APT", package.name),
        )
    }

    /// One `apt upgrade` transaction for the whole selection.
    ///
    /// APT resolves the dependency graph itself; upgrading packages one by one can leave the
    /// system in a half-installed state, so a batch is always a single atomic command.
    fn plan_upgrade_commands(&self, packages: &[InstalledPackage]) -> Vec<PlannedCommand> {
        if packages.is_empty() {
            return Vec::new();
        }
        self.plan_upgrade(None).into_iter().collect()
    }
}
