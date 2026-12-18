//! Provider registry.
//!
//! Ports `Sources/CellarProviders/ProviderCatalog.swift`.

use crate::bun::BunProvider;
use crate::cargo::CargoProvider;
use crate::homebrew::HomebrewProvider;
use crate::js::{NpmProvider, PnpmProvider};
use curlbrew_core::{BinaryLocator, PackageProvider, ProcessCommandRunner};

/// Builds the providers the UI shows, in display order.
pub struct ProviderCatalog;

impl ProviderCatalog {
    /// `Homebrew`, `npm`, `pnpm`, `bun` and `cargo`, in that exact order.
    pub fn make_all(
        locator: BinaryLocator,
        runner: ProcessCommandRunner,
    ) -> Vec<Box<dyn PackageProvider>> {
        vec![
            Box::new(HomebrewProvider::new(locator.clone(), runner)),
            Box::new(NpmProvider::new(locator.clone(), runner)),
            Box::new(PnpmProvider::new(locator.clone(), runner)),
            Box::new(BunProvider::new(locator.clone(), runner)),
            Box::new(CargoProvider::new(locator, runner)),
        ]
    }
}
