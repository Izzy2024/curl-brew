//! Pacman provider (Arch and derivatives).
//!
//! Reads through `pacman` (and `checkupdates` when it is installed); every mutation goes through
//! [`Elevation`], so a normal user gets `sudo -n` and root gets the tool directly.
//!
//! Arch only supports whole-system upgrades. Asking for one package would be a *partial*
//! upgrade, which the project refuses on purpose: [`PackageProvider::plan_upgrade`] returns
//! `None` for a single package and the batch plan is always `pacman -Syu`.

use crate::linux::{
    Elevation, PackageRow, c_locale_env, installed_packages, key_values, read_command, valid_name,
    web_url,
};
use crate::support::{CommandText, ProviderProbe};
use curlbrew_core::{
    CommandRunning, InstalledPackage, Locating, PackageDetails, PackageKind, PackageName,
    PackageProvider, PackageRef, PackageUpgrade, PlannedCommand, ProviderAvailability,
    ProviderFailure, ProviderId, RemotePackage, SearchText,
};

/// Arch packages.
pub struct PacmanProvider<L: Locating, R: CommandRunning> {
    locator: L,
    runner: R,
    is_root: bool,
}

impl<L: Locating, R: CommandRunning> PacmanProvider<L, R> {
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
            ProviderFailure::new(ProviderId::pacman(), format!("{name} no está instalado"))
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
        CommandText::stdout(&result, &ProviderId::pacman())
    }

    /// `<name> <version>` rows from `pacman -Qe` (explicitly installed packages).
    fn parse_installed(text: &str) -> Vec<PackageRow> {
        text.lines()
            .filter_map(|line| {
                let mut parts = line.split_whitespace();
                let name = valid_name(parts.next()?)?;
                Some((
                    name.to_owned(),
                    parts.next().unwrap_or_default().to_owned(),
                    String::new(),
                ))
            })
            .collect()
    }

    /// `<name> <installed> -> <available>` rows from `checkupdates` / `pacman -Qu`.
    fn parse_upgrades(text: &str) -> Vec<PackageUpgrade> {
        text.lines()
            .filter_map(|line| {
                let mut tokens = line.split_whitespace();
                let name = valid_name(tokens.next()?)?;
                let installed = tokens.next()?;
                if tokens.next()? != "->" {
                    return None;
                }
                let available = tokens.next()?;
                Some(PackageUpgrade::new(
                    name,
                    ProviderId::pacman(),
                    PackageKind::SystemPackage,
                    installed,
                    available,
                    false,
                ))
            })
            .collect()
    }

    /// `<repo>/<name> <version> …` header followed by an indented summary line.
    fn parse_search(text: &str) -> Vec<RemotePackage> {
        let mut results = Vec::new();
        let mut lines = text.lines().peekable();
        while let Some(line) = lines.next() {
            let line = line.trim_end();
            // `pacman -Ss` groups rows under a repository banner and indents the summaries.
            if line.is_empty() || line.starts_with(char::is_whitespace) {
                continue;
            }
            let Some((qualified, rest)) = line.split_once(' ') else {
                continue;
            };
            let Some(name) = qualified.split_once('/').map(|(_, name)| name) else {
                continue;
            };
            let Some(name) = valid_name(name) else {
                continue;
            };
            let version = rest
                .split_whitespace()
                .next()
                .filter(|version| !version.is_empty())
                .unwrap_or_default();
            let indented = lines
                .peek()
                .filter(|next| next.starts_with(char::is_whitespace))
                .map(|next| next.trim().to_owned());
            if indented.is_some() {
                lines.next();
            }
            results.push(RemotePackage::new(
                name,
                version,
                indented.unwrap_or_default(),
                ProviderId::pacman(),
                PackageKind::SystemPackage,
            ));
        }
        results
    }

    /// `pacman -Qi` fields: description, homepage and dependencies.
    fn parse_details(text: &str) -> PackageDetails {
        let fields = key_values(text, &["Description", "URL", "Depends On"]);
        PackageDetails {
            summary: fields.get("Description").cloned().unwrap_or_default(),
            homepage: fields.get("URL").and_then(|url| web_url(url)),
            dependencies: fields
                .get("Depends On")
                .map(|value| {
                    value
                        .split_whitespace()
                        // `pacman -Qi` prints the literal `None` when nothing is required.
                        .filter(|dependency| *dependency != "None")
                        .filter_map(|dependency| valid_name(dependency).map(ToOwned::to_owned))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default(),
            pinned: false,
            ..PackageDetails::default()
        }
    }
}

impl<L: Locating, R: CommandRunning> PackageProvider for PacmanProvider<L, R> {
    fn id(&self) -> ProviderId {
        ProviderId::pacman()
    }

    fn display_name(&self) -> &str {
        "Pacman"
    }

    fn availability(&self) -> ProviderAvailability {
        ProviderProbe::availability("pacman", &self.locator, &self.runner, c_locale_env())
    }

    fn installed(&self) -> Result<Vec<InstalledPackage>, ProviderFailure> {
        let pacman = self.binary("pacman")?;
        let text = self.read(&pacman, &["-Qe"], "Paquetes instalados (pacman)")?;
        Ok(installed_packages(
            Self::parse_installed(&text),
            &ProviderId::pacman(),
            PackageKind::SystemPackage,
        ))
    }

    /// `checkupdates` reads the sync databases without touching the system; plain `pacman -Qu`
    /// is the fallback. Both exit non-zero and print nothing when there is nothing to upgrade.
    fn upgrades(&self) -> Result<Vec<PackageUpgrade>, ProviderFailure> {
        let command = match self.locator.locate("checkupdates") {
            Some(checkupdates) => {
                read_command(checkupdates, &[], "Buscar actualizaciones (checkupdates)")
            }
            None => {
                let pacman = self.binary("pacman")?;
                read_command(pacman, &["-Qu"], "Buscar actualizaciones (pacman)")
            }
        };
        let result = self.runner.collect(&command);
        if let Some(failure) = &result.failure {
            return Err(ProviderFailure::new(ProviderId::pacman(), failure.clone()));
        }
        if result.exit_code != Some(0) {
            // 1 (`pacman -Qu`) and 2 (`checkupdates`) both mean "up to date" when nothing is said.
            if result.stdout.trim().is_empty() && result.stderr.trim().is_empty() {
                return Ok(Vec::new());
            }
            return Err(ProviderFailure::new(
                ProviderId::pacman(),
                CommandText::failure_message(&result),
            ));
        }
        Ok(Self::parse_upgrades(&result.stdout))
    }

    fn search(&self, query: &str) -> Result<Vec<RemotePackage>, ProviderFailure> {
        let Some(text) = SearchText::normalize(query) else {
            return Err(ProviderFailure::new(
                ProviderId::pacman(),
                "La búsqueda tiene caracteres no válidos",
            ));
        };
        let pacman = self.binary("pacman")?;
        let output = self.read(
            &pacman,
            &["-Ss", "--", &text],
            format!("Buscar {text} en Pacman"),
        )?;
        Ok(Self::parse_search(&output))
    }

    fn details(&self, package: &InstalledPackage) -> Result<PackageDetails, ProviderFailure> {
        if !PackageName::is_valid(&package.name) {
            return Err(ProviderFailure::new(
                ProviderId::pacman(),
                "Nombre no válido",
            ));
        }
        let pacman = self.binary("pacman")?;
        let text = self.read(
            &pacman,
            &["-Qi", "--", &package.name],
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
            "pacman",
            &["-S", "--noconfirm", "--", &package.name],
            format!("Instalar {} con Pacman", package.name),
        )
    }

    fn plan_uninstall(&self, package: &InstalledPackage) -> Option<PlannedCommand> {
        if !PackageName::is_valid(&package.name) {
            return None;
        }
        Elevation::plan(
            &self.locator,
            self.is_root,
            "pacman",
            &["-R", "--noconfirm", "--", &package.name],
            format!("Desinstalar {} con Pacman", package.name),
        )
    }

    /// Refused: upgrading a single package on Arch is a partial upgrade.
    fn plan_upgrade(&self, package: Option<&InstalledPackage>) -> Option<PlannedCommand> {
        if package.is_some() {
            return None;
        }
        Elevation::plan(
            &self.locator,
            self.is_root,
            "pacman",
            &["-Syu", "--noconfirm"],
            "Actualizar el sistema con Pacman",
        )
    }

    /// One `pacman -Syu` for the whole selection, for the same reason.
    fn plan_upgrade_commands(&self, packages: &[InstalledPackage]) -> Vec<PlannedCommand> {
        if packages.is_empty() {
            return Vec::new();
        }
        self.plan_upgrade(None).into_iter().collect()
    }
}
