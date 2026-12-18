//! Package manager providers and the allowlisted `curl` installer catalog.
//!
//! Ported from the Swift `CellarProviders` module: Homebrew, npm, pnpm, bun and cargo providers
//! behind [`curlbrew_core::PackageProvider`], plus the closed catalog of official `curl` installers.

#![forbid(unsafe_code)]

pub mod bun;
pub mod cargo;
pub mod catalog;
pub mod curl_catalog;
pub mod homebrew;
pub mod js;
pub mod parse;
pub mod support;

pub use bun::BunProvider;
pub use cargo::CargoProvider;
pub use catalog::ProviderCatalog;
pub use curl_catalog::{
    AllowlistedShellRunner, CurlCatalog, CurlInstaller, CurlInstallerStatus, CurlPresence,
};
pub use homebrew::{BrewEnv, HomebrewJSON, HomebrewList, HomebrewProvider};
pub use js::{NpmProvider, PnpmProvider, RegistryClient};
pub use parse::{DependencyJSON, JSUpgrades, RegistrySearch};
pub use support::{
    CommandJSON, CommandText, JSPaths, ProviderProbe, ToolCommand, sort_case_insensitive,
};
