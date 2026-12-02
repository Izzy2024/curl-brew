//! GitHub releases feed validation for Curlbrew self-updates.
//!
//! Stubbed contract; full implementation (port of `AppUpdate.swift`) and tests owned by Lane 1
//! (`lane-core`).

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRelease {
    pub version: String,
    pub tag: String,
    pub asset_name: String,
    pub download_url: String,
    pub notes_url: String,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppUpdateFailure {
    Unreadable,
    NoZip(String),
    RejectedUrl,
}

impl fmt::Display for AppUpdateFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable => f.write_str("La respuesta de GitHub no es una release válida"),
            Self::NoZip(version) => {
                write!(f, "La release {version} no incluye Curlbrew-{version}.zip")
            }
            Self::RejectedUrl => {
                f.write_str("La descarga no apunta a la release de Izzy2024/curl-brew")
            }
        }
    }
}

impl std::error::Error for AppUpdateFailure {}

pub struct AppUpdateFeed;

impl AppUpdateFeed {
    pub const REPOSITORY: &'static str = "Izzy2024/curl-brew";
    pub const BUNDLE_IDENTIFIER: &'static str = "app.curlbrew.macos";
    pub const FEED_URL: &'static str =
        "https://api.github.com/repos/Izzy2024/curl-brew/releases/latest";

    pub fn release(_data: &[u8], _newer_than: &str) -> Result<Option<AppRelease>, AppUpdateFailure> {
        Ok(None)
    }

    pub fn validate_bundle(_plist_data: &[u8], _version: &str) -> bool {
        false
    }
}
