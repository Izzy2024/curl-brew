//! Instalación de una release de Curlbrew sobre esta misma copia.
//!
//! Port de `Sources/CurlbrewApp/AppUpdateInstaller.swift`. Todo lo que se descarga se comprueba
//! antes de tocar el disco, y el reemplazo del bundle es un intercambio en el mismo volumen con
//! vuelta atrás: si el segundo paso falla, la copia original vuelve a su sitio.
//!
//! Reglas duras:
//! - Solo `https` y solo servidores de releases de GitHub ([`ALLOWED_HOSTS`]); cada salto de
//!   redirección se valida a mano porque las redirecciones automáticas están desactivadas.
//! - Un zip de más de [`MAX_ZIP_BYTES`] y un bundle expandido de más de [`MAX_EXPANDED_BYTES`]
//!   se rechazan antes de escribir nada.
//! - El bundle nuevo tiene que declarar el identificador y la versión esperados, ser `arm64` y
//!   pasar `codesign --verify --deep --strict`.

mod install;

pub use install::{install_release, relaunch};

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use curlbrew_core::{AppRelease, AppUpdateFeed};
use sha2::{Digest, Sha256};

pub const MAX_ZIP_BYTES: u64 = 80 * 1024 * 1024;
/// Tamaño máximo del bundle ya expandido (200 MB).
pub const MAX_EXPANDED_BYTES: u64 = 200 * 1024 * 1024;
/// Entradas que puede tener el zip. Un `Curlbrew.app` real trae unos cientos (el binario y sus
/// recursos); decenas de miles de entradas solo sirven para agotar rutas o inodos.
pub const MAX_ARCHIVE_ENTRIES: usize = 10_000;
/// Profundidad máxima al recorrer un bundle. Un `.app` real no pasa de ~10 niveles.
pub const MAX_TREE_DEPTH: usize = 64;
/// Saltos de redirección que se siguen a mano antes de rendirse.
pub const MAX_REDIRECTS: usize = 5;
/// Tamaño máximo de la respuesta JSON del feed de GitHub (4 MB).
const MAX_FEED_BYTES: u64 = 4 * 1024 * 1024;
/// Nombre del ejecutable dentro del bundle.
pub(super) const EXECUTABLE: &str = "Curlbrew";
/// Servidores que pueden servir una release de Curlbrew.
pub const ALLOWED_HOSTS: [&str; 4] = [
    "github.com",
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
    "github-releases.githubusercontent.com",
];

/// Por qué no se pudo actualizar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppUpdateError {
    /// La red o el servidor fallaron.
    Download(String),
    /// Una redirección llevó a un sitio que no es un servidor de releases.
    Redirect(String),
    /// El archivo o el bundle son más grandes de lo esperado.
    TooLarge,
    /// El SHA-256 del archivo no coincide con el de la release.
    ChecksumMismatch,
    /// El zip no se pudo abrir.
    Unpack(String),
    /// El bundle no declara el identificador, la versión, la arquitectura o la firma esperados.
    Bundle,
    /// El intercambio de bundles falló.
    Replace(String),
    /// La app quedó actualizada pero no se pudo volver a abrir.
    Relaunch(String),
}

impl fmt::Display for AppUpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Download(detail) => write!(f, "No se pudo descargar la release: {detail}"),
            Self::Redirect(host) => write!(
                f,
                "La descarga se desvió a {host}, que no es un servidor de releases de GitHub"
            ),
            Self::TooLarge => f.write_str("El archivo de la release es más grande de lo esperado"),
            Self::ChecksumMismatch => {
                f.write_str("El archivo descargado no coincide con el resumen SHA-256 de la release")
            }
            Self::Unpack(detail) => write!(f, "No se pudo abrir el zip: {detail}"),
            Self::Bundle => f.write_str(
                "El zip no contiene un Curlbrew.app válido con la versión, firma y arquitectura esperadas",
            ),
            Self::Replace(detail) => write!(f, "No se pudo reemplazar la app: {detail}"),
            Self::Relaunch(detail) => {
                write!(f, "La app quedó actualizada, pero no se pudo volver a abrir: {detail}")
            }
        }
    }
}

impl std::error::Error for AppUpdateError {}

/// La copia instalada de Curlbrew.
pub struct AppLocation;

impl AppLocation {
    /// El bundle que se puede reemplazar, o `None` cuando esta copia no es un `.app` propio (un
    /// binario suelto) o corre translocada desde un temporal de cuarentena.
    pub fn bundle() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        bundle_from_exe_path(&exe)
    }
}

/// `.../Curlbrew.app` a partir de la ruta del ejecutable que corre, si tiene la forma esperada.
pub fn bundle_from_exe_path(exe: &Path) -> Option<PathBuf> {
    if exe.file_name()?.to_str()? != EXECUTABLE {
        return None;
    }
    let macos = exe.parent()?;
    if macos.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents = macos.parent()?;
    if contents.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let bundle = contents.parent()?;
    if bundle.extension()?.to_str()? != "app" {
        return None;
    }
    // Una app translocada es un temporal de cuarentena de AppKit: no se puede reemplazar.
    if bundle.to_string_lossy().contains("/AppTranslocation/") {
        return None;
    }
    Some(bundle.to_path_buf())
}

/// La versión de esta copia: `CURLBREW_VERSION`, el `Info.plist` del bundle, o la del crate.
pub fn current_version() -> String {
    if let Ok(version) = std::env::var("CURLBREW_VERSION")
        && !version.trim().is_empty()
    {
        return version.trim().to_owned();
    }
    if let Some(bundle) = AppLocation::bundle()
        && let Ok(plist) = std::fs::read_to_string(bundle.join("Contents/Info.plist"))
        && let Some(version) = plist_version(&plist)
    {
        return version;
    }
    env!("CARGO_PKG_VERSION").to_owned()
}

/// `CFBundleShortVersionString` leído del XML del `Info.plist`.
fn plist_version(xml: &str) -> Option<String> {
    let key = "<key>CFBundleShortVersionString</key>";
    let after = xml.split_once(key)?.1;
    let rest = after.split_once("<string>")?.1;
    let value = rest.split_once("</string>")?.0.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

/// Host of a URL `https`, ya normalizado a minúsculas. Cualquier otro esquema no vale.
///
/// La autoridad se rechaza entera si contiene `\`, espacios o caracteres de control: los parsers
/// WHATWG tratan `\` como separador de ruta en URLs especiales, así que
/// `https://evil.example\@github.com/x.zip` es `evil.example` para el cliente HTTP y `github.com`
/// para un `rsplit_once('@')` ingenuo. Un esquema en mayúsculas también se acepta, porque
/// cualquier cliente lo normaliza.
pub fn https_host(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("HTTPS://"))
        .or_else(|| url.strip_prefix("Https://"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty()
        || authority.contains('\\')
        || authority.contains(' ')
        || authority.chars().any(char::is_control)
    {
        return None;
    }
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = host_port.split(':').next().unwrap_or("");
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

/// Valida una URL de descarga: `https` y host en [`ALLOWED_HOSTS`]. Devuelve el host aceptado.
pub fn validate_redirect_url(url: &str) -> Result<String, AppUpdateError> {
    let host =
        https_host(url).ok_or_else(|| AppUpdateError::Redirect("un sitio sin https".to_owned()))?;
    let allowed: HashSet<&str> = ALLOWED_HOSTS.into_iter().collect();
    if allowed.contains(host.as_str()) {
        Ok(host)
    } else {
        Err(AppUpdateError::Redirect(host))
    }
}

/// Resuelve una cabecera `Location` contra la URL que la emitió (absoluta, `//host/x` o `/x`).
pub fn resolve_location(base: &str, location: &str) -> Option<String> {
    let location = location.trim();
    if location.is_empty() {
        return None;
    }
    if location.starts_with("https://") || location.starts_with("http://") {
        return Some(location.to_owned());
    }
    let host = https_host(base)?;
    if let Some(rest) = location.strip_prefix("//") {
        return Some(format!("https://{rest}"));
    }
    if location.starts_with('/') {
        return Some(format!("https://{host}{location}"));
    }
    let dir = base.rsplit_once('/').map_or(base, |(head, _)| head);
    Some(format!("{dir}/{location}"))
}

/// SHA-256 de `bytes` en hexadecimal minúscula.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// `true` cuando `bytes` coincide con `expected` (hex, sin distinguir mayúsculas).
pub fn check_sha256(bytes: &[u8], expected: &str) -> bool {
    let expected = expected.trim().to_ascii_lowercase();
    !expected.is_empty() && sha256_hex(bytes) == expected
}

pub(super) fn agent(max_redirects: u32) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .max_redirects(max_redirects)
        .max_redirects_will_error(false)
        .build();
    ureq::Agent::new_with_config(config)
}

/// Consulta la última release publicada y la devuelve solo si es más nueva que `current`.
///
/// `Ok(None)` cuando todavía no hay ninguna release publicada (GitHub responde 404).
pub fn check_latest_release(current: &str) -> Result<Option<AppRelease>, String> {
    let agent = agent(3);
    let response = agent
        .get(AppUpdateFeed::FEED_URL)
        .header("User-Agent", "Curlbrew")
        .header("Accept", "application/vnd.github+json")
        .call();
    match response {
        Ok(mut response) if response.status().as_u16() == 200 => {
            let bytes = response
                .body_mut()
                .with_config()
                .limit(MAX_FEED_BYTES)
                .read_to_vec()
                .map_err(|error| format!("No se pudo leer la respuesta de GitHub: {error}"))?;
            AppUpdateFeed::release(&bytes, current).map_err(|failure| failure.to_string())
        }
        Ok(response) if response.status().as_u16() == 404 => Ok(None),
        Ok(response) => Err(format!(
            "GitHub respondió {} al buscar la release",
            response.status().as_u16()
        )),
        Err(error) => Err(format!("No se pudo consultar GitHub: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_redirect_url_accepts_only_github_release_hosts() {
        assert_eq!(
            validate_redirect_url(
                "https://github.com/Izzy2024/curl-brew/releases/download/v1/Curlbrew-1.0.0.zip"
            ),
            Ok("github.com".to_owned())
        );
        assert_eq!(
            validate_redirect_url("https://objects.githubusercontent.com/x/y.zip?sig=1"),
            Ok("objects.githubusercontent.com".to_owned())
        );
        assert!(matches!(
            validate_redirect_url("http://github.com/x.zip"),
            Err(AppUpdateError::Redirect(_))
        ));
        assert!(matches!(
            validate_redirect_url("https://evil.example.com/Curlbrew.zip"),
            Err(AppUpdateError::Redirect(_))
        ));
        // Una barra invertida hace que un parser WHATWG lea `evil.example` como autoridad;
        // el validador no debe aceptarla como github.com.
        assert!(matches!(
            validate_redirect_url("https://evil.example\\@github.com/x.zip"),
            Err(AppUpdateError::Redirect(_))
        ));
        assert!(matches!(
            validate_redirect_url("https://github.com\\@evil.example/x.zip"),
            Err(AppUpdateError::Redirect(_))
        ));
        assert!(matches!(
            validate_redirect_url("https://github.com./x.zip"),
            Err(AppUpdateError::Redirect(_))
        ));
        assert_eq!(
            validate_redirect_url("Https://objects.githubusercontent.com/x.zip"),
            Ok("objects.githubusercontent.com".to_owned())
        );
    }

    #[test]
    fn resolve_location_handles_relative_redirects() {
        let base = "https://github.com/Izzy2024/curl-brew/releases/download/v1/Curlbrew.zip";
        assert_eq!(
            resolve_location(base, "/next.zip").as_deref(),
            Some("https://github.com/next.zip")
        );
        assert_eq!(
            resolve_location(base, "//objects.githubusercontent.com/a.zip").as_deref(),
            Some("https://objects.githubusercontent.com/a.zip")
        );
        assert_eq!(
            resolve_location(base, "sibling.zip").as_deref(),
            Some("https://github.com/Izzy2024/curl-brew/releases/download/v1/sibling.zip")
        );
        assert_eq!(resolve_location(base, "  "), None);
    }

    #[test]
    fn check_sha256_matches_the_known_digest() {
        // SHA-256 de "curlbrew".
        let digest = sha256_hex(b"curlbrew");
        assert_eq!(
            digest,
            "94b6dfad44c40c27b7e8e27b2da84e2745fe4c6e7d7f3a95031cce923039c015"
        );
        assert!(check_sha256(b"curlbrew", &digest));
        assert!(check_sha256(b"curlbrew", &digest.to_ascii_uppercase()));
        assert!(!check_sha256(b"curlbrew ", &digest));
        assert!(!check_sha256(b"curlbrew", ""));
    }

    #[test]
    fn bundle_from_exe_path_requires_a_real_app_and_rejects_translocation() {
        let inside = PathBuf::from("/Applications/Curlbrew.app/Contents/MacOS/Curlbrew");
        assert_eq!(
            bundle_from_exe_path(&inside),
            Some(PathBuf::from("/Applications/Curlbrew.app"))
        );
        let translocated = PathBuf::from(
            "/private/var/folders/x/AppTranslocation/9A5F/d/Curlbrew.app/Contents/MacOS/Curlbrew",
        );
        assert_eq!(bundle_from_exe_path(&translocated), None);
        assert_eq!(
            bundle_from_exe_path(&PathBuf::from("/tmp/target/debug/Curlbrew")),
            None
        );
        assert_eq!(
            bundle_from_exe_path(&PathBuf::from(
                "/Applications/Curlbrew.app/Contents/MacOS/Other"
            )),
            None
        );
        assert_eq!(
            bundle_from_exe_path(&PathBuf::from(
                "/Applications/Curlbrew.app/Resources/Curlbrew"
            )),
            None
        );
    }

    #[test]
    fn plist_version_reads_the_short_version_string() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>app.curlbrew.macos</string>
  <key>CFBundleShortVersionString</key>
  <string>1.2.3</string>
</dict></plist>"#;
        assert_eq!(plist_version(xml).as_deref(), Some("1.2.3"));
        assert_eq!(plist_version("<plist></plist>"), None);
    }
}
