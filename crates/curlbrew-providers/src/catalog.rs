//! Provider registry.
//!
//! Ports `Sources/CellarProviders/ProviderCatalog.swift` plus the per-platform selection: macOS
//! keeps the `v1.2.0` list unchanged, Linux only announces the managers that are really
//! installed, so an inventory never shows a provider that cannot do anything.

use crate::apt::AptProvider;
use crate::bun::BunProvider;
use crate::cargo::CargoProvider;
use crate::dnf::DnfProvider;
use crate::flatpak::FlatpakProvider;
use crate::homebrew::HomebrewProvider;
use crate::js::{NpmProvider, PnpmProvider};
use crate::pacman::PacmanProvider;
use curlbrew_core::{BinaryLocator, Locating, PackageProvider, ProcessCommandRunner, ProviderId};

/// Builds the providers the UI shows, in display order.
pub struct ProviderCatalog;

impl ProviderCatalog {
    /// The provider list for the platform this binary was built for.
    pub fn make_all(
        locator: BinaryLocator,
        runner: ProcessCommandRunner,
    ) -> Vec<Box<dyn PackageProvider>> {
        Self::make_for_platform(cfg!(target_os = "macos"), locator, runner)
    }

    /// The provider list for an explicit platform, so both layouts stay testable on either host.
    ///
    /// macOS: `Homebrew`, `npm`, `pnpm`, `bun` and `cargo`, exactly as `v1.2.0` shipped them.
    /// Linux: the native managers that exist on this machine (`apt`, `dnf`, `pacman`, `flatpak`),
    /// then Homebrew as Linuxbrew without casks, then the four cross-platform providers.
    pub fn make_for_platform(
        is_macos: bool,
        locator: BinaryLocator,
        runner: ProcessCommandRunner,
    ) -> Vec<Box<dyn PackageProvider>> {
        if is_macos {
            return Self::universal(locator, runner);
        }
        let mut providers: Vec<Box<dyn PackageProvider>> = Vec::new();
        if Self::installed(&locator, ProviderId::APT) {
            providers.push(Box::new(AptProvider::new(locator.clone(), runner)));
        }
        if Self::installed(&locator, ProviderId::DNF) {
            providers.push(Box::new(DnfProvider::new(locator.clone(), runner)));
        }
        if Self::installed(&locator, ProviderId::PACMAN) {
            providers.push(Box::new(PacmanProvider::new(locator.clone(), runner)));
        }
        if Self::installed(&locator, ProviderId::FLATPAK) {
            providers.push(Box::new(FlatpakProvider::new(locator.clone(), runner)));
        }
        // The Homebrew binary is `brew`, not the provider id.
        if Self::installed(&locator, "brew") {
            // Linuxbrew has no casks: cask listings are never run on Linux.
            providers.push(Box::new(HomebrewProvider::with_casks(
                locator.clone(),
                runner,
                false,
            )));
        }
        providers.extend(Self::cross_platform(locator, runner));
        providers
    }

    /// The five providers that exist on every platform, in display order.
    fn universal(
        locator: BinaryLocator,
        runner: ProcessCommandRunner,
    ) -> Vec<Box<dyn PackageProvider>> {
        let mut providers: Vec<Box<dyn PackageProvider>> =
            vec![Box::new(HomebrewProvider::new(locator.clone(), runner))];
        providers.extend(Self::cross_platform(locator, runner));
        providers
    }

    /// The JS and Rust toolchains, which work the same way on either platform.
    fn cross_platform(
        locator: BinaryLocator,
        runner: ProcessCommandRunner,
    ) -> Vec<Box<dyn PackageProvider>> {
        vec![
            Box::new(NpmProvider::new(locator.clone(), runner)),
            Box::new(PnpmProvider::new(locator.clone(), runner)),
            Box::new(BunProvider::new(locator.clone(), runner)),
            Box::new(CargoProvider::new(locator, runner)),
        ]
    }

    /// True when `binary` resolves to an executable on this machine.
    fn installed(locator: &BinaryLocator, binary: &str) -> bool {
        locator.locate(binary).is_some()
    }
}
