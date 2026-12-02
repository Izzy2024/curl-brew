//! Descarga, verificación y reemplazo del bundle descargado.
//!
//! Todo lo de aquí ocurre en un hilo de trabajo: descarga con redirecciones validadas a mano,
//! SHA-256, `ditto`, comprobaciones de bundle y el intercambio atómico con vuelta atrás.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use curlbrew_core::{AppRelease, AppUpdateFeed, CommandRunning, PlannedCommand};

use super::{
    AppUpdateError, EXECUTABLE, MAX_EXPANDED_BYTES, MAX_REDIRECTS, MAX_ZIP_BYTES, agent,
    check_sha256, resolve_location, sha256_hex, validate_redirect_url,
};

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
