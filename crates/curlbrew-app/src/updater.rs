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

use std::collections::HashSet;
use std::fmt;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use curlbrew_core::{AppRelease, AppUpdateFeed, CommandRunning, PlannedCommand};
use sha2::{Digest, Sha256};

/// Tamaño máximo del zip de la release (80 MB).
pub const MAX_ZIP_BYTES: u64 = 80 * 1024 * 1024;
/// Tamaño máximo del bundle ya expandido (200 MB).
pub const MAX_EXPANDED_BYTES: u64 = 200 * 1024 * 1024;
/// Saltos de redirección que se siguen a mano antes de rendirse.
pub const MAX_REDIRECTS: usize = 5;
/// Tamaño máximo de la respuesta JSON del feed de GitHub (4 MB).
const MAX_FEED_BYTES: u64 = 4 * 1024 * 1024;
/// Nombre del ejecutable dentro del bundle.
const EXECUTABLE: &str = "Curlbrew";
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

/// Host de una URL `https`, ya normalizado a minúsculas. Cualquier otro esquema no vale.
pub fn https_host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let host = host_port.split(':').next().unwrap_or("");
    if host.is_empty() || host.contains('\\') || host.contains(' ') || host.starts_with('.') {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

/// Valida una URL de descarga: `https` y host en [`ALLOWED_HOSTS`]. Devuelve el host aceptado.
pub fn validate_redirect_url(url: &str) -> Result<String, AppUpdateError> {
    let host = https_host(url).ok_or_else(|| AppUpdateError::Redirect("un sitio sin https".to_owned()))?;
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

fn agent(max_redirects: u32) -> ureq::Agent {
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

/// Descarga una release, la verifica, la expande y reemplaza `bundle` con ella.
///
/// `on_log` recibe cada paso con el mismo formato que el registro de la ventana.
pub fn install_release(
    release: &AppRelease,
    bundle: &Path,
    runner: &dyn CommandRunning,
    on_log: &mut dyn FnMut(&str, bool),
) -> Result<(), AppUpdateError> {
    let work = temp_work_dir()?;
    let result = install_in(release, bundle, runner, on_log, &work);
    let _ = std::fs::remove_dir_all(&work);
    result
}

fn install_in(
    release: &AppRelease,
    bundle: &Path,
    runner: &dyn CommandRunning,
    on_log: &mut dyn FnMut(&str, bool),
    work: &Path,
) -> Result<(), AppUpdateError> {
    let asset = if release.asset_name.is_empty() {
        format!("Curlbrew-{}.zip", release.version)
    } else {
        release.asset_name.clone()
    };
    on_log(&format!("Descargando {}", release.download_url), false);
    let bytes = download(&release.download_url, on_log)?;
    let zip = work.join(&asset);
    write_private(&zip, &bytes)?;
    on_log(&format!("Guardado {} · {} bytes", zip.display(), bytes.len()), false);

    if let Some(expected) = release.sha256.as_deref()
        && !expected.trim().is_empty()
    {
        if !check_sha256(&bytes, expected) {
            return Err(AppUpdateError::ChecksumMismatch);
        }
        on_log(&format!("SHA-256 verificado: {}", sha256_hex(&bytes)), false);
    }

    let unpacked = work.join("unpacked");
    std::fs::create_dir_all(&unpacked).map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
    let extract = PlannedCommand::new(
        vec![
            "/usr/bin/ditto".to_owned(),
            "-x".to_owned(),
            "-k".to_owned(),
            zip.to_string_lossy().into_owned(),
            unpacked.to_string_lossy().into_owned(),
        ],
        format!("Abrir {asset}"),
    );
    on_log(&format!("$ {}", extract.display()), false);
    let extracted = runner.collect(&extract);
    if !extracted.succeeded() {
        return Err(AppUpdateError::Unpack(failure_text(&extracted)));
    }

    let expanded = directory_size(&unpacked)?;
    if expanded == 0 || expanded > MAX_EXPANDED_BYTES {
        return Err(AppUpdateError::TooLarge);
    }

    let app = unpacked.join(format!("{EXECUTABLE}.app"));
    let plist = std::fs::read(app.join("Contents/Info.plist")).map_err(|_| AppUpdateError::Bundle)?;
    if !AppUpdateFeed::validate_bundle(&plist, &release.version) {
        return Err(AppUpdateError::Bundle);
    }
    let binary = app.join("Contents/MacOS").join(EXECUTABLE);
    if !is_executable(&binary) {
        return Err(AppUpdateError::Bundle);
    }

    let arch = PlannedCommand::new(
        vec![
            "/usr/bin/lipo".to_owned(),
            "-archs".to_owned(),
            binary.to_string_lossy().into_owned(),
        ],
        "Comprobar que el binario es arm64".to_owned(),
    );
    on_log(&format!("$ {}", arch.display()), false);
    let arches = runner.collect(&arch);
    if !arches.succeeded() || arches.stdout.trim() != "arm64" {
        return Err(AppUpdateError::Bundle);
    }

    let verify = PlannedCommand::new(
        vec![
            "/usr/bin/codesign".to_owned(),
            "--verify".to_owned(),
            "--deep".to_owned(),
            "--strict".to_owned(),
            app.to_string_lossy().into_owned(),
        ],
        "Comprobar la firma del bundle".to_owned(),
    );
    on_log(&format!("$ {}", verify.display()), false);
    if !runner.collect(&verify).succeeded() {
        return Err(AppUpdateError::Bundle);
    }

    on_log(&format!("Reemplazando {}", bundle.display()), false);
    swap_bundle(bundle, &app)?;

    let quarantine = PlannedCommand::new(
        vec![
            "/usr/bin/xattr".to_owned(),
            "-cr".to_owned(),
            bundle.to_string_lossy().into_owned(),
        ],
        "Quitar la cuarentena de la copia nueva".to_owned(),
    );
    on_log(&format!("$ {}", quarantine.display()), false);
    let _ = runner.collect(&quarantine);
    Ok(())
}

/// Vuelve a abrir la copia recién instalada como instancia nueva (`open -n`).
pub fn relaunch(bundle: &Path) -> Result<(), AppUpdateError> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg("-n")
        .arg(bundle)
        .status();
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(AppUpdateError::Relaunch(format!(
            "open terminó con {}",
            status.code().unwrap_or(-1)
        ))),
        Err(error) => Err(AppUpdateError::Relaunch(error.to_string())),
    }
}

/// Descarga `url` siguiendo redirecciones a mano, con tope de tamaño.
fn download(url: &str, on_log: &mut dyn FnMut(&str, bool)) -> Result<Vec<u8>, AppUpdateError> {
    let agent = agent(0);
    let mut current = url.to_owned();
    let mut hops = 0;
    loop {
        validate_redirect_url(&current)?;
        let response = agent
            .get(&current)
            .header("User-Agent", "Curlbrew")
            .call()
            .map_err(|error| AppUpdateError::Download(error.to_string()))?;
        let status = response.status();
        if status.is_redirection() {
            if hops >= MAX_REDIRECTS {
                return Err(AppUpdateError::Download(
                    "demasiadas redirecciones".to_owned(),
                ));
            }
            let location = response
                .headers()
                .get("location")
                .and_then(|value| value.to_str().ok())
                .ok_or_else(|| {
                    AppUpdateError::Download("una redirección sin destino".to_owned())
                })?;
            let next = resolve_location(&current, location)
                .ok_or_else(|| AppUpdateError::Redirect("un destino ilegible".to_owned()))?;
            on_log(&format!("Redirigido a {next}"), false);
            current = next;
            hops += 1;
            continue;
        }
        if status.as_u16() != 200 {
            return Err(AppUpdateError::Download(format!(
                "el servidor respondió {}",
                status.as_u16()
            )));
        }
        let mut response = response;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_ZIP_BYTES)
            .read_to_vec()
            .map_err(|error| AppUpdateError::Download(error.to_string()))?;
        if bytes.is_empty() || bytes.len() as u64 > MAX_ZIP_BYTES {
            return Err(AppUpdateError::TooLarge);
        }
        return Ok(bytes);
    }
}

/// Intercambio atómico dentro del mismo volumen, con vuelta atrás si el segundo paso falla.
fn swap_bundle(bundle: &Path, replacement: &Path) -> Result<(), AppUpdateError> {
    let parent = bundle
        .parent()
        .ok_or_else(|| AppUpdateError::Replace("el bundle no tiene carpeta padre".to_owned()))?;
    let staging = parent.join(format!(
        ".{}.curlbrew-new",
        bundle
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(EXECUTABLE)
    ));
    let backup = parent.join(format!(
        ".{}.curlbrew-old",
        bundle
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(EXECUTABLE)
    ));
    let _ = std::fs::remove_dir_all(&staging);
    let _ = std::fs::remove_dir_all(&backup);
    copy_tree(replacement, &staging).map_err(|error| AppUpdateError::Replace(error.to_string()))?;
    std::fs::rename(bundle, &backup).map_err(|error| AppUpdateError::Replace(error.to_string()))?;
    match std::fs::rename(&staging, bundle) {
        Ok(()) => {
            let _ = std::fs::remove_dir_all(&backup);
            Ok(())
        }
        Err(error) => {
            let _ = std::fs::rename(&backup, bundle);
            let _ = std::fs::remove_dir_all(&staging);
            Err(AppUpdateError::Replace(error.to_string()))
        }
    }
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_symlink() {
            let link = std::fs::read_link(entry.path())?;
            std::os::unix::fs::symlink(link, &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn temp_work_dir() -> Result<PathBuf, AppUpdateError> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("curlbrew-update-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|error| AppUpdateError::Download(error.to_string()))?;
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    Ok(dir)
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), AppUpdateError> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .map_err(|error| AppUpdateError::Download(error.to_string()))?;
    let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    file.write_all(bytes)
        .map_err(|error| AppUpdateError::Download(error.to_string()))
}

fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

fn directory_size(path: &Path) -> Result<u64, AppUpdateError> {
    let mut total = 0u64;
    let entries =
        std::fs::read_dir(path).map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
    for entry in entries {
        let entry = entry.map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
        let meta = entry
            .metadata()
            .map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
        if meta.is_dir() {
            total += directory_size(&entry.path())?;
        } else if meta.is_file() {
            total += meta.len();
        }
    }
    Ok(total)
}

fn failure_text(result: &curlbrew_core::CommandResult) -> String {
    if let Some(failure) = &result.failure
        && !failure.is_empty()
    {
        return failure.clone();
    }
    let stderr = result.stderr.trim();
    if !stderr.is_empty() {
        return stderr.to_owned();
    }
    format!(
        "el comando terminó con código {}",
        result.exit_code.unwrap_or(-1)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_redirect_url_accepts_only_github_release_hosts() {
        assert_eq!(
            validate_redirect_url("https://github.com/Izzy2024/curl-brew/releases/download/v1/Curlbrew-1.0.0.zip"),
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
        assert!(matches!(
            validate_redirect_url("https://github.com.evil.example/x.zip"),
            Err(AppUpdateError::Redirect(_))
        ));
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
            bundle_from_exe_path(&PathBuf::from("/Applications/Curlbrew.app/Contents/MacOS/Other")),
            None
        );
        assert_eq!(
            bundle_from_exe_path(&PathBuf::from("/Applications/Curlbrew.app/Resources/Curlbrew")),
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
