//! Package manager providers and the allowlisted `curl` installer catalog.
//!
//! Ported from the Swift `CellarProviders` module: Homebrew, npm, pnpm, bun and cargo providers
//! behind [`curlbrew_core::PackageProvider`], the native Linux managers (`apt`, `dnf`, `pacman`,
//! `flatpak`), plus the closed catalog of official `curl` installers.

#![forbid(unsafe_code)]

pub mod apt;
pub mod bun;
pub mod cargo;
pub mod catalog;
pub mod curl_catalog;
pub mod dnf;
pub mod flatpak;
pub mod homebrew;
pub mod js;
pub mod linux;
pub mod pacman;
pub mod parse;
pub mod support;

pub use apt::AptProvider;
pub use bun::BunProvider;
pub use cargo::CargoProvider;
pub use catalog::ProviderCatalog;
pub use curl_catalog::{
    AllowlistedShellRunner, CurlCatalog, CurlInstaller, CurlInstallerStatus, CurlPresence,
    default_shell,
};
pub use dnf::DnfProvider;
pub use flatpak::FlatpakProvider;
pub use homebrew::{BrewEnv, HomebrewJSON, HomebrewList, HomebrewProvider};
pub use js::{NpmProvider, PnpmProvider, RegistryClient};
pub use linux::{Elevation, c_locale_env};
pub use pacman::PacmanProvider;
pub use parse::{DependencyJSON, JSUpgrades, RegistrySearch};
pub use support::{
    CommandJSON, CommandText, JSPaths, ProviderProbe, ToolCommand, sort_case_insensitive,
};
