//! Acciones del estado: navegación, avisos, registro, operaciones propuestas, ejecución y
//! actualización de la app.
//!
//! La regla de seguridad vive aquí: los `propose_*` solo rellenan [`AppState::pending`] y el
//! único punto que corre comandos es [`AppState::start_execute`].

use std::process::{Command, Stdio};
use std::sync::Arc;

use curlbrew_core::{
    CancelToken, InstalledPackage, PackageKindFilter, ProviderFailure, ProviderId,
};
use rune::TextEdit;

use crate::updater;

use super::backend::{BgEvent, load_inventory, load_upgrades, wake};
use super::{AppState, InstallerFilter, LOG_LIMIT, LogLine, Section, StatusNotice};

pub(crate) fn valid_web_url(url: &str) -> bool {
    if url
        .chars()
        .any(|character| character.is_control() || character.is_whitespace())
    {
        return false;
    }
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') || authority.contains('\\') {
        return false;
    }
    let host = authority;
    !host.is_empty()
        && !host.starts_with(':')
        && host.chars().any(|character| character.is_alphanumeric())
}

fn valid_finder_path(path: &str) -> bool {
    !path.is_empty()
        && path.starts_with('/')
        && !path
            .chars()
            .any(|character| character == '\0' || character.is_control())
        && !path.split('/').any(|segment| segment == "..")
}

impl AppState {
    // --- navegación --------------------------------------------------------------

    /// Cambia de sección. Limpia el buscador y el filtro de tipo, porque un filtro de otro gestor
    /// dejaría la lista vacía, y suelta la selección de paquete.
    pub fn select_section(&mut self, section: Section) {
        if self.section == section {
            return;
        }
        let leaving_provider = !matches!(section, Section::Provider(_));
        self.section = section;
        self.query = TextEdit::new("");
        self.kind_filter = PackageKindFilter::All;
        self.installer_query = TextEdit::new("");
        self.installer_filter = InstallerFilter::All;
        if leaving_provider {
            self.upgrades_only = false;
        }
        self.select(None);
    }

    /// Selecciona un paquete y pide su detalle en segundo plano.
    pub fn select(&mut self, package: Option<InstalledPackage>) {
        self.selected_package_id = package.as_ref().map(|p| p.id.clone());
        self.details = None;
        self.detail_error = None;
        self.detail_generation = self.detail_generation.wrapping_add(1);
        let generation = self.detail_generation;
        let Some(package) = package else { return };
        let Ok(provider) = self.provider_or_error(&package.provider) else {
            self.error_message = Some(format!("{} no está disponible", package.provider));
            return;
        };
        let provider = Arc::clone(provider);
        let tx = self.sender.clone();
        let waker = self.waker.clone();
        let id = package.id.clone();
        let spawned = rune::task::spawn("curlbrew details", move || {
            let result = provider
                .details(&package)
                .map_err(|failure: ProviderFailure| failure.to_string());
            let _ = tx.send(BgEvent::Details {
                generation,
                package_id: id,
                result,
            });
            wake(waker);
        });
        if spawned.is_err() {
            self.detail_error = Some("No se pudo cargar el detalle".to_owned());
        }
    }

    pub fn open_provider(&mut self, id: ProviderId) {
        self.select_section(Section::Provider(id));
    }

    /// Lectura sincrónica de inventario y actualizaciones. La usan las escenas y las pruebas
    /// headless, que necesitan el estado ya poblado antes del primer fotograma; la app real
    /// lanza el mismo trabajo en un hilo ([`Self::start_reload`]).
    pub fn reload_blocking(&mut self) {
        let (snapshots, packages, installers) = load_inventory(
            &self.providers,
            Arc::clone(&self.locator),
            Arc::clone(&self.process_runner),
            &self.home,
            self.installer_fixture.as_deref(),
        );
        self.snapshots = snapshots;
        self.packages = packages;
        self.installers = installers;
        if self.installer_selection.is_none() {
            self.installer_selection = self.installers.first().map(|s| s.id().to_owned());
        }
        self.upgrades_by_id = load_upgrades(&self.providers, &CancelToken::new())
            .into_iter()
            .map(|u| (u.id.clone(), u))
            .collect();
        self.is_busy = false;
        self.is_checking_upgrades = false;
    }

    /// Selección con el detalle resuelto en el acto (escenas y pruebas).
    pub fn select_now(&mut self, package: Option<InstalledPackage>) {
        self.select(package.clone());
        let Some(package) = package else { return };
        let Ok(provider) = self.provider_or_error(&package.provider) else {
            return;
        };
        match provider.details(&package) {
            Ok(details) => self.details = Some(details),
            Err(failure) => self.detail_error = Some(failure.to_string()),
        }
    }

    pub fn select_installer(&mut self, id: impl Into<String>) {
        self.installer_selection = Some(id.into());
    }

    // --- avisos ------------------------------------------------------------------

    pub fn show_notice(&mut self, text: impl Into<String>, is_error: bool) {
        self.notice = Some(StatusNotice {
            text: text.into(),
            is_error,
        });
        self.notice_ttl = None;
    }

    pub fn dismiss_notice(&mut self) {
        self.notice = None;
        self.notice_ttl = None;
    }

    pub fn fail(&mut self, message: impl Into<String>) {
        self.error_message = Some(message.into());
    }

    pub fn dismiss_error(&mut self) {
        self.error_message = None;
    }

    /// Alterna la imagen de fondo decorativa y guarda la preferencia en producción.
    ///
    /// El aviso distingue entre "cambió y se guardó" y "cambió, pero no se pudo guardar": si la
    /// persistencia falla en silencio el usuario ve el cambio, reinicia la app y lo encuentra
    /// revertido sin ninguna pista de por qué.
    pub fn toggle_background(&mut self) {
        self.show_background = !self.show_background;
        let saved = if self.autoload {
            super::save_preferences(&self.home, self.show_background, self.theme_mode)
        } else {
            true
        };
        let on = self.show_background;
        self.show_notice(
            match (on, saved) {
                (true, true) => "Imagen de fondo activada".to_owned(),
                (false, true) => "Imagen de fondo oculta".to_owned(),
                (true, false) => {
                    "Imagen de fondo activada. No se pudo guardar la preferencia".to_owned()
                }
                (false, false) => {
                    "Imagen de fondo oculta. No se pudo guardar la preferencia".to_owned()
                }
            },
            !saved,
        );
    }

    /// Cambia entre sistema, claro y oscuro, persistiendo la elección en producción.
    pub fn cycle_theme(&mut self) {
        self.theme_mode = self.theme_mode.next();
        let saved = if self.autoload {
            super::save_preferences(&self.home, self.show_background, self.theme_mode)
        } else {
            true
        };
        let label = self.theme_mode.label();
        self.show_notice(
            if saved {
                format!("Tema: {label}")
            } else {
                format!("Tema: {label}. No se pudo guardar la preferencia")
            },
            !saved,
        );
    }

    /// Abre una dirección HTTP(S) con el selector de macOS, nunca con un shell.
    pub fn open_web(&mut self, url: &str) {
        let trimmed = url.trim();
        if !valid_web_url(trimmed) {
            self.show_notice("La dirección web no es válida", true);
            return;
        }
        if !self.autoload {
            self.show_notice(format!("Vista previa: abriría {trimmed}"), false);
            return;
        }
        let spawned = Command::new("/usr/bin/open")
            .arg(trimmed)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                self.show_notice(format!("Abriendo {trimmed}"), false);
            }
            Err(_) => self.show_notice("No se pudo abrir la dirección web", true),
        }
    }

    /// Revela una ruta absoluta en Finder sin interpretar sus segmentos como comandos.
    pub fn reveal_in_finder(&mut self, path: &str) {
        let trimmed = path.trim();
        if !valid_finder_path(trimmed) {
            self.show_notice("La ruta no es válida", true);
            return;
        }
        if !self.autoload {
            self.show_notice(
                format!("Vista previa: mostraría {trimmed} en Finder"),
                false,
            );
            return;
        }
        let spawned = Command::new("/usr/bin/open")
            .args(["-R", trimmed])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                self.show_notice(format!("Mostrando {trimmed} en Finder"), false);
            }
            Err(_) => self.show_notice("No se pudo mostrar la ruta en Finder", true),
        }
    }

    // --- registro ----------------------------------------------------------------

    pub fn append_log(&mut self, text: &str, is_error: bool) {
        for line in text.lines() {
            if !line.trim().is_empty() {
                self.append_log_line(line.to_owned(), is_error);
            }
        }
    }

    pub fn append_log_line(&mut self, text: String, is_error: bool) {
        self.log_lines.push(LogLine {
            text,
            is_error,
            is_progress: false,
        });
        self.trim_log();
    }

    /// Reescribe la última línea de progreso en su sitio en vez de añadir una por paso.
    pub fn upsert_progress_log(&mut self, text: String, finalize: bool) {
        if let Some(last) = self.log_lines.last_mut()
            && last.is_progress
        {
            last.text = text;
            last.is_error = false;
            last.is_progress = !finalize;
            return;
        }
        self.log_lines.push(LogLine {
            text,
            is_error: false,
            is_progress: !finalize,
        });
        self.trim_log();
    }

    fn trim_log(&mut self) {
        if self.log_lines.len() > LOG_LIMIT {
            let extra = self.log_lines.len() - LOG_LIMIT;
            self.log_lines.drain(..extra);
        }
    }

    pub fn clear_log(&mut self) {
        self.log_lines.clear();
        self.active_progress = None;
    }

    pub fn copy_log(&mut self, tx: &mut rune::Tx) {
        if self.log_lines.is_empty() {
            return;
        }
        let text = self.log_text();
        tx.copy(text);
        self.show_notice("Registro copiado al portapapeles", false);
    }

    /// Copia un texto cualquiera (un comando) al portapapeles.
    pub fn copy_text(&mut self, tx: &mut rune::Tx, text: impl Into<String>, notice: &str) {
        tx.copy(text.into());
        self.show_notice(notice.to_owned(), false);
    }

    // --- lectura de inventario y actualizaciones ---------------------------------

    /// Relee instalaciones y actualizaciones de todos los gestores.
    pub fn start_reload(&mut self) {
        self.cancel.cancel();
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.cancel = CancelToken::new();
        let cancel = self.cancel.clone();
        self.active_progress = None;
        self.active_step_text = None;
        self.is_busy = true;
        let providers = self.providers.clone();
        let locator = self.locator.clone();
        let runner = Arc::clone(&self.process_runner);
        let home = self.home.clone();
        let fixture = self.installer_fixture.clone();
        let tx = self.sender.clone();
        let waker = self.waker.clone();
        let spawned = rune::task::spawn("curlbrew inventory", move || {
            let inventory = load_inventory(&providers, locator, runner, &home, fixture.as_deref());
            if cancel.is_cancelled() {
                return;
            }
            let _ = tx.send(BgEvent::Inventory {
                generation,
                snapshots: inventory.0,
                packages: inventory.1,
                installers: inventory.2,
            });
            let upgrades = load_upgrades(&providers, &cancel);
            if cancel.is_cancelled() {
                return;
            }
            let _ = tx.send(BgEvent::Upgrades {
                generation,
                upgrades,
            });
            wake(waker);
        });
        if spawned.is_err() {
            self.is_busy = false;
            self.fail("No se pudo leer el inventario");
        }
    }

    // --- diálogo de instalación --------------------------------------------------

    pub fn begin_install(&mut self, provider: &ProviderId) {
        self.install_provider = Some(provider.clone());
        self.install_query = TextEdit::new("");
        self.install_results.clear();
        self.install_error = None;
        self.install_busy = false;
        self.install_presented = true;
    }

    pub fn close_install(&mut self) {
        self.install_presented = false;
        self.install_busy = false;
    }

    pub fn search_install(&mut self) {
        let Some(id) = self.install_provider.clone() else {
            return;
        };
        let Ok(provider) = self.provider_or_error(&id) else {
            let message = format!("{} no está disponible", self.display_name(&id));
            self.install_error = Some(message);
            return;
        };
        let provider = Arc::clone(provider);
        let query = self.install_query.text.clone();
        self.install_generation = self.install_generation.wrapping_add(1);
        let generation = self.install_generation;
        self.install_busy = true;
        self.install_error = None;
        let tx = self.sender.clone();
        let waker = self.waker.clone();
        let spawned = rune::task::spawn("curlbrew search", move || {
            let result = provider
                .search(&query)
                .map_err(|failure: ProviderFailure| failure.to_string());
            let _ = tx.send(BgEvent::Search { generation, result });
            wake(waker);
        });
        if spawned.is_err() {
            self.install_busy = false;
            self.install_error = Some("No se pudo buscar".to_owned());
        }
    }

    // --- actualización de la app -------------------------------------------------

    pub fn check_for_app_update(&mut self, announce: bool) {
        if self.is_checking_app_update || self.is_updating_app {
            return;
        }
        self.update_generation = self.update_generation.wrapping_add(1);
        let generation = self.update_generation;
        self.is_checking_app_update = true;
        let version = self.app_version.clone();
        let tx = self.sender.clone();
        let waker = self.waker.clone();
        let spawned = rune::task::spawn("curlbrew update check", move || {
            let result = updater::check_latest_release(&version);
            let _ = tx.send(BgEvent::AppUpdate {
                generation,
                announce,
                result,
            });
            wake(waker);
        });
        if spawned.is_err() {
            self.is_checking_app_update = false;
            if announce {
                self.fail("No se pudo buscar una actualización de Curlbrew");
            }
        }
    }

    /// Abre el diálogo de actualización, o explica por qué esta copia no se puede reemplazar.
    pub fn present_app_update(&mut self) {
        if self.offered_update.is_none() {
            return;
        }
        if updater::AppLocation::bundle().is_none() {
            self.fail(
                "Esta copia no se puede reemplazar. Muévela a Aplicaciones y ábrela desde ahí.",
            );
            return;
        }
        self.app_update_presented = true;
    }

    pub fn close_app_update(&mut self) {
        self.app_update_presented = false;
    }

    pub fn install_offered_update(&mut self) {
        let Some(release) = self.offered_update.clone() else {
            return;
        };
        let Some(bundle) = updater::AppLocation::bundle() else {
            self.app_update_presented = false;
            self.fail(
                "Esta copia no se puede reemplazar. Muévela a Aplicaciones y ábrela desde ahí.",
            );
            return;
        };
        self.app_update_presented = false;
        self.is_updating_app = true;
        let runner = Arc::clone(&self.process_runner);
        let tx = self.sender.clone();
        let waker = self.waker.clone();
        let version = release.version.clone();
        let spawned = rune::task::spawn("curlbrew update install", move || {
            let mut log = |text: &str, is_error: bool| {
                let _ = tx.send(BgEvent::Log {
                    text: text.to_owned(),
                    is_error,
                });
            };
            let result = updater::install_release(&release, &bundle, runner.as_ref(), &mut log)
                .map_err(|error| error.to_string())
                .and_then(|()| updater::relaunch(&bundle).map_err(|error| error.to_string()));
            let _ = tx.send(BgEvent::AppUpdateInstalled { version, result });
            wake(waker);
        });
        if spawned.is_err() {
            self.is_updating_app = false;
            self.fail("No se pudo empezar la actualización");
        }
    }
}
