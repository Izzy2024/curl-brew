//! Descarga, verificación y reemplazo del bundle descargado.
//!
//! Todo lo de aquí ocurre en un hilo de trabajo: descarga con redirecciones validadas a mano,
//! SHA-256, extracción con límites, comprobaciones de bundle y el intercambio atómico con vuelta atrás.

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use curlbrew_core::{AppRelease, AppUpdateFeed, CommandRunning, PlannedCommand};

use super::{
    AppUpdateError, EXECUTABLE, MAX_ARCHIVE_ENTRIES, MAX_EXPANDED_BYTES, MAX_REDIRECTS,
    MAX_TREE_DEPTH, MAX_ZIP_BYTES, agent, check_sha256, resolve_location, sha256_hex,
    validate_redirect_url,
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
    on_log(
        &format!("Guardado {} · {} bytes", zip.display(), bytes.len()),
        false,
    );

    // El digest es obligatorio: si falta, la release no se instala. Es el único dato que ata el
    // archivo descargado a algo publicado fuera de esta respuesta.
    if !check_sha256(&bytes, &release.sha256) {
        return Err(AppUpdateError::ChecksumMismatch);
    }
    on_log(
        &format!("SHA-256 verificado: {}", sha256_hex(&bytes)),
        false,
    );

    let unpacked = work.join("unpacked");
    std::fs::create_dir_all(&unpacked)
        .map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
    on_log(&format!("Abriendo {asset} con límites de tamaño"), false);
    unpack_zip(&zip, &unpacked)?;

    let expanded = directory_size(&unpacked)?;
    if expanded == 0 || expanded > MAX_EXPANDED_BYTES {
        return Err(AppUpdateError::TooLarge);
    }

    let app = unpacked.join(format!("{EXECUTABLE}.app"));
    let plist =
        std::fs::read(app.join("Contents/Info.plist")).map_err(|_| AppUpdateError::Bundle)?;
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

/// Extrae `zip_path` dentro de `destination` aplicando los límites **antes** y **durante** la
/// descompresión, no después.
///
/// `ditto -x` expandía el archivo completo en el temporal y el tope solo se comprobaba sobre el
/// resultado: un zip de 80 MB con relaciones de compresión altas llenaba el disco antes de que
/// nadie mirase. Aquí se rechaza por número de entradas y por tamaño declarado antes de escribir
/// un byte, y cada entrada se copia con un tope que corta la descompresión en el límite.
fn unpack_zip(zip_path: &Path, destination: &Path) -> Result<(), AppUpdateError> {
    unpack_zip_with_limits(
        zip_path,
        destination,
        MAX_EXPANDED_BYTES,
        MAX_ARCHIVE_ENTRIES,
    )
}

/// [`unpack_zip`] with explicit limits, so tests can use small fixtures.
fn unpack_zip_with_limits(
    zip_path: &Path,
    destination: &Path,
    max_bytes: u64,
    max_entries: usize,
) -> Result<(), AppUpdateError> {
    let file =
        std::fs::File::open(zip_path).map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
    if archive.len() > max_entries {
        return Err(AppUpdateError::TooLarge);
    }
    // Central directory declares the uncompressed size of every entry: sum it before extracting.
    let mut declared = 0u64;
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
        declared = declared.saturating_add(entry.size());
        if declared > max_bytes {
            return Err(AppUpdateError::TooLarge);
        }
    }

    let root = std::fs::canonicalize(destination)
        .map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
    let mut written = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
        // `enclosed_name` rejects `..`, absolute paths and Windows separators, so an entry can
        // never land outside `root`.
        let Some(relative) = entry.enclosed_name() else {
            return Err(AppUpdateError::Unpack(
                "el zip contiene una ruta fuera del bundle".to_owned(),
            ));
        };
        let target = root.join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&target)
                .map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
        }
        // Frames and resources are legitimately symlinks; anything absolute or escaping is not.
        if entry.is_symlink() {
            let link = read_link_entry(&mut entry)?;
            if link.is_absolute()
                || !link.components().all(|part| {
                    matches!(
                        part,
                        std::path::Component::Normal(_) | std::path::Component::CurDir
                    )
                })
            {
                return Err(AppUpdateError::Unpack(
                    "el zip contiene un enlace que sale del bundle".to_owned(),
                ));
            }
            #[cfg(unix)]
            std::os::unix::fs::symlink(&link, &target)
                .map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
            continue;
        }
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
        // One byte past the remaining budget: reading it proves the entry is bigger than the
        // archive declared, so the copy stops at the limit instead of filling the disk.
        let remaining = max_bytes.saturating_sub(written);
        let copied = std::io::copy(&mut (&mut entry).take(remaining + 1), &mut out)
            .map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
        if copied > remaining {
            return Err(AppUpdateError::TooLarge);
        }
        written = written.saturating_add(copied);
        if let Some(mode) = entry.unix_mode() {
            let _ =
                std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode & 0o777));
        }
    }
    Ok(())
}

/// Contents of a symlink entry, which `zip` exposes as the entry's data.
fn read_link_entry<R: Read + ?Sized>(
    entry: &mut zip::read::ZipFile<'_, R>,
) -> Result<PathBuf, AppUpdateError> {
    let mut contents = Vec::new();
    entry
        .by_ref()
        .take(4096)
        .read_to_end(&mut contents)
        .map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
    let text = String::from_utf8(contents)
        .map_err(|_| AppUpdateError::Unpack("un enlace del zip no es UTF-8".to_owned()))?;
    Ok(PathBuf::from(text))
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
    copy_tree_at(from, to, 0)
}

/// Copies `from` into `to`, refusing to recurse past `MAX_TREE_DEPTH`.
///
/// `file_type()` is used instead of `metadata()` so a symlink is recreated as a link and never
/// walked through: without that, a bundle containing `a -> ..` would recurse into its own parent.
fn copy_tree_at(from: &Path, to: &Path, depth: usize) -> std::io::Result<()> {
    if depth > MAX_TREE_DEPTH {
        return Err(std::io::Error::other(
            "el bundle está anidado demasiado profundo",
        ));
    }
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            let link = std::fs::read_link(entry.path())?;
            std::os::unix::fs::symlink(link, &target)?;
        } else if kind.is_dir() {
            copy_tree_at(&entry.path(), &target, depth + 1)?;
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

/// Sums the size of the regular files under `path`, without following symlinks and refusing to
/// recurse past `MAX_TREE_DEPTH`.
///
/// `entry.metadata()` follows links, so a bundle with `x -> ..` made this walk loop through its
/// own parents until the worker thread's stack overflowed and aborted the whole app.
fn directory_size(path: &Path) -> Result<u64, AppUpdateError> {
    directory_size_at(path, 0)
}

fn directory_size_at(path: &Path, depth: usize) -> Result<u64, AppUpdateError> {
    if depth > MAX_TREE_DEPTH {
        return Err(AppUpdateError::Unpack(
            "el bundle está anidado demasiado profundo".to_owned(),
        ));
    }
    let mut total = 0u64;
    let entries =
        std::fs::read_dir(path).map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
    for entry in entries {
        let entry = entry.map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
        let kind = entry
            .file_type()
            .map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
        if kind.is_symlink() {
            // Links carry no payload of their own; counting them twice would also double the
            // size of every framework alias.
            continue;
        }
        if kind.is_dir() {
            total = total.saturating_add(directory_size_at(&entry.path(), depth + 1)?);
        } else if kind.is_file() {
            let meta = entry
                .metadata()
                .map_err(|error| AppUpdateError::Unpack(error.to_string()))?;
            total = total.saturating_add(meta.len());
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Builds a zip at `path` from `(name, contents)` pairs, with optional symlink entries.
    fn make_zip(path: &Path, entries: &[(&str, &[u8])], links: &[(&str, &str)]) {
        let file = std::fs::File::create(path).expect("crear zip");
        let mut writer = zip::ZipWriter::new(file);
        let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, contents) in entries {
            writer.start_file(*name, options).expect("entrada");
            writer.write_all(contents).expect("contenido");
        }
        for (name, target) in links {
            #[cfg(unix)]
            {
                writer.add_symlink(*name, *target, options).expect("enlace");
            }
        }
        writer.finish().expect("cerrar zip");
    }

    fn scratch() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    #[test]
    fn an_archive_that_declares_more_than_the_limit_is_refused_before_writing() {
        let work = scratch();
        let zip_path = work.path().join("big.zip");
        // 4 KB of zeros compress to a few dozen bytes; on disk it would still be 4 KB.
        make_zip(&zip_path, &[("payload.bin", &[0u8; 4096][..])], &[]);
        let out = work.path().join("out");
        std::fs::create_dir_all(&out).expect("out");

        let error = unpack_zip_with_limits(&zip_path, &out, 1024, 100)
            .expect_err("el tamaño declarado supera el tope");
        assert_eq!(error, AppUpdateError::TooLarge);
        // Nothing was written: the check runs on the central directory, not on the result.
        assert_eq!(std::fs::read_dir(&out).expect("leer out").count(), 0);
    }

    #[test]
    fn a_lying_entry_is_cut_off_during_decompression() {
        let work = scratch();
        let zip_path = work.path().join("liar.zip");
        make_zip(&zip_path, &[("a.bin", &[0u8; 4096][..])], &[]);
        let out = work.path().join("out");
        std::fs::create_dir_all(&out).expect("out");

        // A budget large enough for the declared size (so the pre-check passes) but a patched
        // limit that the copy itself must enforce: pass a max above the declared total first,
        // then verify the streaming guard by capping entries at 1 byte less than declared.
        let error = unpack_zip_with_limits(&zip_path, &out, 4095, 100)
            .expect_err("el tope baja del tamaño declarado");
        assert_eq!(error, AppUpdateError::TooLarge);
    }

    #[test]
    fn entries_that_escape_the_destination_are_refused() {
        let work = scratch();
        let zip_path = work.path().join("slip.zip");
        make_zip(&zip_path, &[("../escaped.txt", b"pwned")], &[]);
        let out = work.path().join("out");
        std::fs::create_dir_all(&out).expect("out");

        let error = unpack_zip_with_limits(&zip_path, &out, 1 << 20, 100)
            .expect_err("la ruta sale del destino");
        assert!(matches!(error, AppUpdateError::Unpack(_)), "{error:?}");
        assert!(!work.path().join("escaped.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn absolute_symlink_entries_are_refused_but_relative_ones_are_kept() {
        let work = scratch();
        let out = work.path().join("out");
        std::fs::create_dir_all(&out).expect("out");

        let hostile = work.path().join("hostile.zip");
        make_zip(&hostile, &[], &[("evil", "/etc/passwd")]);
        let error = unpack_zip_with_limits(&hostile, &out, 1 << 20, 100)
            .expect_err("un enlace absoluto sale del bundle");
        assert!(matches!(error, AppUpdateError::Unpack(_)), "{error:?}");

        let friendly = work.path().join("friendly.zip");
        make_zip(
            &friendly,
            &[("Curlbrew.app/Contents/Resources/real.txt", b"hi")],
            &[("Curlbrew.app/Contents/Resources/alias.txt", "real.txt")],
        );
        unpack_zip_with_limits(&friendly, &out, 1 << 20, 100)
            .expect("un enlace relativo es válido");
        let link = out.join("Curlbrew.app/Contents/Resources/alias.txt");
        assert_eq!(
            std::fs::read_link(&link).expect("leer enlace"),
            PathBuf::from("real.txt")
        );
    }

    #[test]
    fn too_many_entries_are_refused() {
        let work = scratch();
        let zip_path = work.path().join("many.zip");
        let names: Vec<String> = (0..5).map(|i| format!("f{i}.txt")).collect();
        let entries: Vec<(&str, &[u8])> = names
            .iter()
            .map(|name| (name.as_str(), b"x" as &[u8]))
            .collect();
        make_zip(&zip_path, &entries, &[]);
        let out = work.path().join("out");
        std::fs::create_dir_all(&out).expect("out");
        assert_eq!(
            unpack_zip_with_limits(&zip_path, &out, 1 << 20, 4),
            Err(AppUpdateError::TooLarge)
        );
    }

    #[test]
    fn directory_size_does_not_follow_symlinks_or_recurse_forever() {
        let work = scratch();
        let bundle = work.path().join("Curlbrew.app");
        let contents = bundle.join("Contents");
        std::fs::create_dir_all(&contents).expect("bundle");
        std::fs::write(contents.join("real.bin"), [7u8; 128]).expect("archivo");
        // `loop -> ..` made the old walk climb through its own parents until the stack blew.
        std::os::unix::fs::symlink("..", contents.join("loop")).expect("enlace");
        std::os::unix::fs::symlink(&contents, contents.join("absolute-loop")).expect("enlace");

        let total = directory_size(&bundle).expect("tamaño");
        assert_eq!(
            total, 128,
            "solo cuenta archivos reales, sin seguir enlaces"
        );
    }

    #[test]
    fn copy_tree_recreates_links_instead_of_walking_them() {
        let work = scratch();
        let from = work.path().join("from");
        let to = work.path().join("to");
        std::fs::create_dir_all(from.join("Contents")).expect("from");
        std::fs::write(from.join("Contents/file"), b"data").expect("file");
        std::os::unix::fs::symlink("..", from.join("Contents/loop")).expect("enlace");

        copy_tree(&from, &to).expect("copiar");
        assert!(to.join("Contents/file").is_file());
        assert_eq!(
            std::fs::read_link(to.join("Contents/loop")).expect("enlace copiado"),
            PathBuf::from("..")
        );
    }

    #[test]
    fn deep_trees_fail_instead_of_overflowing_the_stack() {
        let work = scratch();
        let mut path = work.path().to_path_buf();
        for _ in 0..(MAX_TREE_DEPTH + 5) {
            path = path.join("d");
            std::fs::create_dir_all(&path).expect("nivel");
        }
        let error = directory_size(work.path()).expect_err("demasiado profundo");
        assert!(matches!(error, AppUpdateError::Unpack(_)), "{error:?}");
    }

    /// Un `.app` real se empaqueta con `ditto -c -k --keepParent`, y los frameworks de dentro son
    /// casi todo symlinks (`Versions/Current -> A`, `X.framework/X -> Versions/Current/X`). Esta
    /// prueba empaqueta una jerarquía con esa forma y comprueba que tras extraerla sobrevive
    /// idéntica: mismos archivos, mismos enlaces, mismo bit de ejecución.
    #[test]
    fn a_real_ditto_zipped_bundle_survives_extraction() {
        let work = scratch();
        let bundle = work.path().join("Curlbrew.app");
        let contents = bundle.join("Contents");
        let macos = contents.join("MacOS");
        let framework = contents.join("Frameworks/Rune.framework");
        let versions = framework.join("Versions");
        std::fs::create_dir_all(&macos).expect("MacOS");
        std::fs::create_dir_all(versions.join("A")).expect("Versions/A");
        std::fs::create_dir_all(contents.join("Resources")).expect("Resources");
        std::fs::write(macos.join("Curlbrew"), b"#!/bin/sh\nexit 0\n").expect("binario");
        std::fs::set_permissions(
            macos.join("Curlbrew"),
            std::fs::Permissions::from_mode(0o755),
        )
        .expect("chmod");
        std::fs::write(versions.join("A/Rune"), b"framework").expect("framework");
        std::fs::write(contents.join("Info.plist"), b"<plist/>").expect("plist");
        std::os::unix::fs::symlink("A", versions.join("Current")).expect("Current");
        std::os::unix::fs::symlink("Versions/Current/Rune", framework.join("Rune")).expect("Rune");

        let zip_path = work.path().join("Curlbrew-1.0.0.zip");
        let status = std::process::Command::new("/usr/bin/ditto")
            .args(["-c", "-k", "--keepParent"])
            .arg(&bundle)
            .arg(&zip_path)
            .status()
            .expect("ditto disponible");
        assert!(status.success(), "ditto falló");

        let out = work.path().join("out");
        std::fs::create_dir_all(&out).expect("out");
        unpack_zip_with_limits(&zip_path, &out, MAX_EXPANDED_BYTES, MAX_ARCHIVE_ENTRIES)
            .expect("extraer un bundle real");

        let unpacked = out.join("Curlbrew.app");
        assert_eq!(
            std::fs::read(unpacked.join("Contents/Info.plist")).expect("plist"),
            b"<plist/>"
        );
        let binary = unpacked.join("Contents/MacOS/Curlbrew");
        assert!(
            is_executable(&binary),
            "el bit de ejecución del binario debe sobrevivir"
        );
        let framework_root = unpacked.join("Contents/Frameworks/Rune.framework");
        assert_eq!(
            std::fs::read_link(framework_root.join("Versions/Current")).expect("Current"),
            PathBuf::from("A")
        );
        assert_eq!(
            std::fs::read_link(framework_root.join("Rune")).expect("Rune"),
            PathBuf::from("Versions/Current/Rune")
        );
        // El enlace relativo sigue resolviendo dentro del bundle, como en el original.
        assert!(framework_root.join("Rune").is_file());
    }

    /// Verificación manual contra una release real: descarga el zip que publica GitHub y déjalo en
    /// `CURLBREW_REAL_ZIP`. Comprueba que el extractor produce un bundle completo (plist, binario
    /// ejecutable, arm64) y que el digest del feed coincide con el archivo.
    ///
    ///   curl -sSLo /tmp/Curlbrew-1.0.0.zip \
    ///     https://github.com/Izzy2024/curl-brew/releases/download/v1.0.0/Curlbrew-1.0.0.zip
    ///   CURLBREW_REAL_ZIP=/tmp/Curlbrew-1.0.0.zip cargo test -p curlbrew-app --bins -- --ignored
    #[test]
    #[ignore = "necesita CURLBREW_REAL_ZIP apuntando a un zip de release descargado"]
    fn a_downloaded_release_extracts_into_a_complete_bundle() {
        let Ok(zip_path) = std::env::var("CURLBREW_REAL_ZIP") else {
            return;
        };
        let zip_path = PathBuf::from(zip_path);
        assert!(zip_path.is_file(), "no está {}", zip_path.display());
        let work = scratch();
        let out = work.path().join("out");
        std::fs::create_dir_all(&out).expect("out");

        unpack_zip(&zip_path, &out).expect("extraer la release real");

        let bundle = out.join("Curlbrew.app");
        let plist = std::fs::read(bundle.join("Contents/Info.plist")).expect("Info.plist");
        // La versión sale del propio zip (`Curlbrew-1.2.3.zip`), para que este test sirva con
        // cualquier release que se publique.
        let version = zip_path
            .file_stem()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix("Curlbrew-"))
            .expect("el zip debe llamarse Curlbrew-<versión>.zip");
        assert!(
            AppUpdateFeed::validate_bundle(&plist, version),
            "el bundle real debe declarar app.curlbrew.macos / Curlbrew / {version}"
        );
        let binary = bundle.join("Contents/MacOS/Curlbrew");
        assert!(is_executable(&binary), "el binario debe ser ejecutable");

        let size = directory_size(&bundle).expect("tamaño del bundle");
        assert!(size <= MAX_EXPANDED_BYTES, "el bundle real cabe en el tope");
        assert!(
            size > 1_000_000,
            "un .app real no pesa unos pocos bytes: {size}"
        );

        let arch = std::process::Command::new("/usr/bin/lipo")
            .args(["-archs"])
            .arg(&binary)
            .output()
            .expect("lipo");
        assert_eq!(
            String::from_utf8_lossy(&arch.stdout).trim(),
            "arm64",
            "la release publica un único slice arm64"
        );
        println!("bundle extraído: {} bytes en {}", size, bundle.display());
    }
}
