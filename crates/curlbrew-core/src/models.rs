//! Core domain models and the [`PackageProvider`] trait.
//!
//! Ported 1:1 from `Sources/CellarCore/Models.swift`.

use crate::command::PlannedCommand;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Identifier for a package manager (e.g. `"homebrew"`, `"apt"`, `"flatpak"`, `"npm"`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProviderId(pub String);

impl ProviderId {
    pub const HOMEBREW: &'static str = "homebrew";
    pub const NPM: &'static str = "npm";
    pub const PNPM: &'static str = "pnpm";
    pub const BUN: &'static str = "bun";
    pub const CARGO: &'static str = "cargo";
    pub const APT: &'static str = "apt";
    pub const DNF: &'static str = "dnf";
    pub const PACMAN: &'static str = "pacman";
    pub const FLATPAK: &'static str = "flatpak";

    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn homebrew() -> Self {
        Self::new(Self::HOMEBREW)
    }

    pub fn npm() -> Self {
        Self::new(Self::NPM)
    }

    pub fn pnpm() -> Self {
        Self::new(Self::PNPM)
    }

    pub fn bun() -> Self {
        Self::new(Self::BUN)
    }

    pub fn cargo() -> Self {
        Self::new(Self::CARGO)
    }

    pub fn apt() -> Self {
        Self::new(Self::APT)
    }

    pub fn dnf() -> Self {
        Self::new(Self::DNF)
    }

    pub fn pacman() -> Self {
        Self::new(Self::PACMAN)
    }

    pub fn flatpak() -> Self {
        Self::new(Self::FLATPAK)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for ProviderId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<String> for ProviderId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PackageKind {
    Formula,
    Cask,
    GlobalPackage,
    Tool,
    /// Native distribution package (`apt`, `dnf`, `pacman`).
    SystemPackage,
    /// Flatpak application.
    Flatpak,
}

impl PackageKind {
    pub const ALL: [Self; 6] = [
        Self::Formula,
        Self::Cask,
        Self::GlobalPackage,
        Self::Tool,
        Self::SystemPackage,
        Self::Flatpak,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Formula => "formula",
            Self::Cask => "cask",
            Self::GlobalPackage => "globalPackage",
            Self::Tool => "tool",
            Self::SystemPackage => "systemPackage",
            Self::Flatpak => "flatpak",
        }
    }
}

pub fn package_identity(provider: &ProviderId, kind: PackageKind, name: &str) -> String {
    format!("{}\t{}\t{}", provider.as_str(), kind.as_str(), name)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PackageRef {
    pub name: String,
    pub kind: PackageKind,
}

impl PackageRef {
    pub fn new(name: impl Into<String>, kind: PackageKind) -> Self {
        Self {
            name: name.into(),
            kind,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InstalledPackage {
    pub id: String,
    pub name: String,
    pub version: String,
    pub provider: ProviderId,
    pub kind: PackageKind,
    pub summary: String,
    pub location: Option<String>,
}

impl InstalledPackage {
    pub fn new(
        name: impl Into<String>,
        version: impl Into<String>,
        provider: ProviderId,
        kind: PackageKind,
    ) -> Self {
        let name = name.into();
        let id = package_identity(&provider, kind, &name);
        Self {
            id,
            name,
            version: version.into(),
            provider,
            kind,
            summary: String::new(),
            location: None,
        }
    }

    pub fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = summary.into();
        self
    }

    pub fn with_location(mut self, location: Option<String>) -> Self {
        self.location = location;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RemotePackage {
    pub id: String,
    pub name: String,
    pub version: String,
    pub summary: String,
    pub provider: ProviderId,
    pub kind: PackageKind,
}

impl RemotePackage {
    pub fn new(
        name: impl Into<String>,
        version: impl Into<String>,
        summary: impl Into<String>,
        provider: ProviderId,
        kind: PackageKind,
    ) -> Self {
        let name = name.into();
        let id = package_identity(&provider, kind, &name);
        Self {
            id,
            name,
            version: version.into(),
            summary: summary.into(),
            provider,
            kind,
        }
    }

    pub fn package_ref(&self) -> PackageRef {
        PackageRef::new(self.name.clone(), self.kind)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PackageUpgrade {
    pub id: String,
    pub name: String,
    pub provider: ProviderId,
    pub kind: PackageKind,
    pub installed_version: String,
    pub available_version: String,
    pub pinned: bool,
}

impl PackageUpgrade {
    pub fn new(
        name: impl Into<String>,
        provider: ProviderId,
        kind: PackageKind,
        installed_version: impl Into<String>,
        available_version: impl Into<String>,
        pinned: bool,
    ) -> Self {
        let name = name.into();
        let id = package_identity(&provider, kind, &name);
        Self {
            id,
            name,
            provider,
            kind,
            installed_version: installed_version.into(),
            available_version: available_version.into(),
            pinned,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PackageDetails {
    pub summary: String,
    pub homepage: Option<String>,
    pub location: Option<String>,
    pub dependencies: Vec<String>,
    pub pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProviderAvailability {
    Available { version: String, binary: String },
    Missing { expected_binary: String },
    Failed { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderFailure {
    pub provider: ProviderId,
    pub message: String,
    /// Packages read before the failure, so the inventory can render partial data instead of empty.
    pub partial: Vec<InstalledPackage>,
}

impl ProviderFailure {
    pub fn new(provider: ProviderId, message: impl Into<String>) -> Self {
        Self {
            provider,
            message: message.into(),
            partial: Vec::new(),
        }
    }

    pub fn with_partial(mut self, partial: Vec<InstalledPackage>) -> Self {
        self.partial = partial;
        self
    }
}

impl fmt::Display for ProviderFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ProviderFailure {}

/// Validation for package names before passing them as argv arguments.
pub struct PackageName;

impl PackageName {
    pub fn is_valid(name: &str) -> bool {
        let count = name.chars().count();
        if !(1..=200).contains(&count) {
            return false;
        }
        let Some(first) = name.chars().next() else {
            return false;
        };
        if matches!(first, '-' | '.' | '/') {
            return false;
        }
        if name.contains("..") || name.contains("//") {
            return false;
        }
        name.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '@' | '.' | '_' | '+' | '/' | '-')
        })
    }
}

/// Validation and normalization for search queries.
pub struct SearchText;

impl SearchText {
    pub fn normalize(text: &str) -> Option<String> {
        let trimmed = text.trim();
        let count = trimmed.chars().count();
        if !(1..=80).contains(&count) {
            return None;
        }
        if trimmed.chars().any(char::is_control) {
            return None;
        }
        Some(trimmed.to_owned())
    }
}

/// Synchronous package manager contract; callers run these methods off the UI thread.
pub trait PackageProvider: Send + Sync {
    fn id(&self) -> ProviderId;
    fn display_name(&self) -> &str;
    fn availability(&self) -> ProviderAvailability;
    fn installed(&self) -> Result<Vec<InstalledPackage>, ProviderFailure>;
    fn search(&self, query: &str) -> Result<Vec<RemotePackage>, ProviderFailure>;

    fn details(&self, package: &InstalledPackage) -> Result<PackageDetails, ProviderFailure> {
        Ok(PackageDetails {
            summary: package.summary.clone(),
            location: package.location.clone(),
            ..Default::default()
        })
    }

    fn upgrades(&self) -> Result<Vec<PackageUpgrade>, ProviderFailure> {
        Ok(Vec::new())
    }

    fn plan_install(&self, package: &PackageRef) -> Option<PlannedCommand>;
    fn plan_uninstall(&self, package: &InstalledPackage) -> Option<PlannedCommand>;
    fn plan_upgrade(&self, package: Option<&InstalledPackage>) -> Option<PlannedCommand>;

    /// Single command for a list of packages (e.g. `npm` transaction).
    fn plan_upgrade_list(&self, _packages: &[InstalledPackage]) -> Option<PlannedCommand> {
        self.plan_upgrade(None)
    }

    /// One command per package sorted case-insensitively by name, so a single failure does not
    /// abort remaining upgrades.
    fn plan_upgrade_commands(&self, packages: &[InstalledPackage]) -> Vec<PlannedCommand> {
        let mut sorted: Vec<&InstalledPackage> = packages.iter().collect();
        sorted.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.name.cmp(&b.name)));
        sorted
            .into_iter()
            .filter_map(|pkg| self.plan_upgrade(Some(pkg)))
            .collect()
    }
}
