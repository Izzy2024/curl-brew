//! GitHub releases feed validation for Curlbrew self-updates.
//!
//! Ported 1:1 from `Sources/CellarCore/AppUpdate.swift`: a push to `main` is not an update;
//! only `releases/latest` with a zip whose name and URL match the tag counts.

use crate::ordering::VersionText;
use serde_json::Value;
use std::cmp::Ordering;
use std::io::Cursor;

/// A validated public release of Curlbrew.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRelease {
    /// Strict `X.Y.Z` version, without the leading `v`.
    pub version: String,
    /// Release tag, e.g. `v0.2.0`.
    pub tag: String,
    /// Asset file name, `Curlbrew-{version}.zip`.
    pub asset_name: String,
    /// Exact download URL inside this repository's releases.
    pub download_url: String,
    /// Release notes page.
    pub notes_url: String,
    /// `sha256:<64 hex>` from the asset digest: always present, because a release that cannot be
    /// verified is not offered.
    pub sha256: String,
}

/// Why the feed did not yield a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppUpdateFailure {
    /// Payload over 1 MB, invalid JSON or a malformed tag.
    Unreadable,
    /// The release does not ship the expected zip (wrong name, foreign host, userinfo,
    /// query or fragment in the URL).
    NoZip(String),
    /// The zip is there but carries no usable `sha256:` digest, so its contents cannot be tied
    /// to anything published out of band.
    NoDigest(String),
    /// Kept for parity with the Swift enum; the current validation folds every bad URL into
    /// [`AppUpdateFailure::NoZip`].
    RejectedUrl,
}

impl std::fmt::Display for AppUpdateFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreadable => f.write_str("La respuesta de GitHub no es una release válida"),
            Self::NoZip(version) => {
                write!(f, "La release {version} no incluye Curlbrew-{version}.zip")
            }
            Self::NoDigest(version) => write!(
                f,
                "La release {version} no publica el SHA-256 de su zip, así que no se puede verificar"
            ),
            Self::RejectedUrl => {
                f.write_str("La descarga no apunta a la release de Izzy2024/curl-brew")
            }
        }
    }
}

impl std::error::Error for AppUpdateFailure {}

/// Validator for the `releases/latest` JSON of this repository.
pub struct AppUpdateFeed;

impl AppUpdateFeed {
    /// `owner/repo` the feed, assets and notes must belong to.
    pub const REPOSITORY: &'static str = "Izzy2024/curl-brew";
    /// Bundle identifier the downloaded app must carry.
    pub const BUNDLE_IDENTIFIER: &'static str = "app.curlbrew.macos";
    /// GitHub API endpoint for the latest public release.
    pub const FEED_URL: &'static str =
        "https://api.github.com/repos/Izzy2024/curl-brew/releases/latest";

    /// `Ok(None)` when there is no stable version newer than `newer_than`.
    ///
    /// `Err` when the newest release does not ship the expected zip or its URL is not
    /// exactly the download of this repository's tag.
    pub fn release(data: &[u8], newer_than: &str) -> Result<Option<AppRelease>, AppUpdateFailure> {
        if data.len() > 1_000_000 {
            return Err(AppUpdateFailure::Unreadable);
        }
        let root: Value = serde_json::from_slice(data).map_err(|_| AppUpdateFailure::Unreadable)?;
        let Some(object) = root.as_object() else {
            return Err(AppUpdateFailure::Unreadable);
        };
        if object.get("draft").and_then(Value::as_bool) == Some(true) {
            return Ok(None);
        }
        if object.get("prerelease").and_then(Value::as_bool) == Some(true) {
            return Ok(None);
        }
        let Some(tag) = object.get("tag_name").and_then(Value::as_str) else {
            return Err(AppUpdateFailure::Unreadable);
        };
        let Some(version) = tag.strip_prefix('v') else {
            return Err(AppUpdateFailure::Unreadable);
        };
        if !Self::is_stable_version(version) {
            return Err(AppUpdateFailure::Unreadable);
        }
        if VersionText::compare(newer_than, version) != Ordering::Less {
            return Ok(None);
        }
        let Some(assets) = object.get("assets").and_then(Value::as_array) else {
            return Err(Self::no_zip(version));
        };
        let name = format!("Curlbrew-{version}.zip");
        let asset = assets
            .iter()
            .find(|asset| asset.get("name").and_then(Value::as_str) == Some(name.as_str()));
        let Some(asset) = asset else {
            return Err(Self::no_zip(version));
        };
        let Some(url) = asset.get("browser_download_url").and_then(Value::as_str) else {
            return Err(Self::no_zip(version));
        };
        if !Self::is_download_url(url, version, &name) {
            return Err(Self::no_zip(version));
        }
        let notes_url = format!(
            "https://github.com/{}/releases/tag/v{version}",
            Self::REPOSITORY
        );
        // Without a digest there is no way to tie the downloaded bytes to anything published
        // outside this response, and `codesign --verify` on an ad-hoc signature proves nothing
        // about who built the bundle. Refuse the update instead of installing unverified code.
        let Some(sha256) = asset
            .get("digest")
            .and_then(Value::as_str)
            .and_then(Self::parse_sha256_digest)
        else {
            return Err(AppUpdateFailure::NoDigest(version.to_owned()));
        };
        Ok(Some(AppRelease {
            version: version.to_owned(),
            tag: tag.to_owned(),
            asset_name: name,
            download_url: url.to_owned(),
            notes_url,
            sha256,
        }))
    }

    /// True when the `Info.plist` of the downloaded bundle matches this app's identity and
    /// the advertised version.
    pub fn validate_bundle(plist_data: &[u8], version: &str) -> bool {
        let Ok(value) = plist::Value::from_reader(Cursor::new(plist_data)) else {
            return false;
        };
        let Some(dictionary) = value.as_dictionary() else {
            return false;
        };
        let string = |key: &str| dictionary.get(key).and_then(plist::Value::as_string);
        string("CFBundleIdentifier") == Some(Self::BUNDLE_IDENTIFIER)
            && string("CFBundleShortVersionString") == Some(version)
            && string("CFBundleExecutable") == Some("Curlbrew")
    }

    /// Strict `X.Y.Z`: exactly three non-empty ASCII-numeric components.
    fn is_stable_version(text: &str) -> bool {
        let parts: Vec<&str> = text.split('.').collect();
        parts.len() == 3
            && parts
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    }

    /// Only this repository's https download URL: no userinfo, no query, no fragment.
    fn is_download_url(text: &str, version: &str, name: &str) -> bool {
        let Some(after_scheme) = text
            .strip_prefix("https://")
            .or_else(|| text.strip_prefix("HTTPS://"))
        else {
            return false;
        };
        if after_scheme.contains('?') || after_scheme.contains('#') {
            return false;
        }
        let Some((host, path)) = after_scheme.split_once('/') else {
            return false;
        };
        if !host.eq_ignore_ascii_case("github.com") || host.contains('@') {
            return false;
        }
        path == format!("{}/releases/download/v{version}/{name}", Self::REPOSITORY)
    }

    /// Normalizes `sha256:<64 hex>` (or bare `<64 hex>`) digests; anything else is ignored.
    fn parse_sha256_digest(raw: &str) -> Option<String> {
        let hex = raw.strip_prefix("sha256:").unwrap_or(raw);
        let normalized = hex.trim().to_lowercase();
        (normalized.len() == 64 && normalized.bytes().all(|b| b.is_ascii_hexdigit()))
            .then_some(normalized)
    }

    fn no_zip(version: &str) -> AppUpdateFailure {
        AppUpdateFailure::NoZip(version.to_owned())
    }
}
