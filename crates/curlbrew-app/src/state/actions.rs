//! Acciones del estado: navegación, avisos, registro, operaciones propuestas, ejecución y
//! actualización de la app.
//!
//! La regla de seguridad vive aquí: los `propose_*` solo rellenan [`AppState::pending`] y el
//! único punto que corre comandos es [`AppState::start_execute`].

use std::sync::Arc;

use curlbrew_core::{
    CancelToken, CommandRunning, InstalledPackage, PackageKindFilter, PackageRef, PackageUpgrade,
    ProviderFailure, ProviderId, UpgradeStep,
};
use curlbrew_providers::{CurlCatalog, CurlInstaller};
use rune::TextEdit;

use crate::updater;

use super::backend::{BgEvent, is_shell, load_inventory, load_upgrades, run_one, wake};
use super::{AppState, LOG_LIMIT, LogLine, PendingOperation, Section, StatusNotice};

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

    // --- operaciones propuestas (nunca ejecutan) ---------------------------------

    pub fn propose_install(&mut self, provider: &ProviderId, package: &PackageRef) {
        match self.provider_or_error(provider) {
            Ok(p) => match p.plan_install(package) {
                Some(command) => {
                    self.pending = Some(PendingOperation::single(
                        format!("Instalar {}", package.name),
                        command,
                        None,
                    ));
                }
                None => self.fail(format!("No se puede instalar {}", package.name)),
            },
            Err(message) => self.fail(message),
        }
    }

    pub fn propose_uninstall(&mut self, package: &InstalledPackage) {
        match self.provider_or_error(&package.provider) {
            Ok(p) => match p.plan_uninstall(package) {
                Some(command) => {
                    self.pending = Some(PendingOperation::single(
                        format!("Desinstalar {}", package.name),
                        command,
                        None,
                    ));
                }
                None => self.fail(format!("No se puede desinstalar {}", package.name)),
            },
            Err(message) => self.fail(message),
        }
    }

    pub fn propose_upgrade(&mut self, package: &InstalledPackage) {
        match self.provider_or_error(&package.provider) {
            Ok(p) => match p.plan_upgrade(Some(package)) {
                Some(command) => {
                    self.pending = Some(PendingOperation::single(
                        format!("Actualizar {}", package.name),
                        command,
                        None,
                    ));
                }
                None => self.fail(format!("No se puede actualizar {}", package.name)),
            },
            Err(message) => self.fail(message),
        }
    }

    /// Propone actualizar desde una entrada del resumen, sin cambiar de sección.
    pub fn propose_upgrade_entry(&mut self, upgrade: &PackageUpgrade) {
        let package = InstalledPackage::new(
            upgrade.name.clone(),
            upgrade.installed_version.clone(),
            upgrade.provider.clone(),
            upgrade.kind,
        );
        self.propose_upgrade(&package);
    }

    /// Un comando por paquete, para que un fallo no aborte el resto.
    pub fn propose_upgrade_all(&mut self, provider: &ProviderId) {
        let Ok(p) = self.provider_or_error(provider) else {
            let message = format!("{} no está disponible", self.display_name(provider));
            self.fail(message);
            return;
        };
        let mut upgrades: Vec<PackageUpgrade> = self
            .upgrades_by_id
            .values()
            .filter(|u| u.provider == *provider)
            .cloned()
            .collect();
        upgrades.sort_by_key(|u| u.name.to_lowercase());
        let packages: Vec<InstalledPackage> = upgrades
            .iter()
            .map(|u| {
                InstalledPackage::new(
                    u.name.clone(),
                    u.installed_version.clone(),
                    u.provider.clone(),
                    u.kind,
                )
            })
            .collect();
        let commands = p.plan_upgrade_commands(&packages);
        if commands.is_empty() {
            let message = if packages.is_empty() {
                format!("No hay actualizaciones de {}", self.display_name(provider))
            } else {
                format!("No se puede actualizar {}", self.display_name(provider))
            };
            self.fail(message);
            return;
        }
        let warning = (commands.len() > 1).then(|| {
            "Si un paquete falla, se continúa con el siguiente.".to_owned()
        });
        self.pending = Some(PendingOperation::batch(
            format!("Actualizar {}", self.display_name(provider)),
            commands,
            warning,
        ));
    }

    pub fn propose_script(&mut self, installer: &CurlInstaller) {
        match CurlCatalog::plan(installer) {
            Some(command) => {
                self.pending = Some(PendingOperation::single(
                    format!("Instalar {}", installer.name),
                    command,
                    Some("Se descarga y ejecuta solo el instalador oficial de arriba.".to_owned()),
                ));
            }
            None => self.fail("Ese instalador no está en la lista blanca"),
        }
    }

    pub fn propose_remove_script(&mut self, installer: &CurlInstaller) {
        match CurlCatalog::plan_uninstall(installer) {
            Some(command) => {
                self.pending = Some(PendingOperation::single(
                    format!("Quitar {}", installer.name),
                    command,
                    Some(
                        "Quita la app y el comando. Los ajustes en ~/.config se quedan.".to_owned(),
                    ),
                ));
            }
            None => self.fail("Ese instalador no está en la lista blanca"),
        }
    }

    pub fn cancel_pending(&mut self) {
        self.pending = None;
    }

    /// El único punto que ejecuta los comandos confirmados.
    pub fn start_execute(&mut self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        if pending.commands.is_empty() {
            return;
        }
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.cancel = CancelToken::new();
        let cancel = self.cancel.clone();
        self.is_busy = true;
        self.dismiss_notice();
        let commands = pending.commands;
        let total = commands.len();
        let direct = Arc::clone(&self.process_runner);
        let shell = Arc::clone(&self.shell_runner);
        let tx = self.sender.clone();
        let waker = self.waker.clone();
        let spawned = rune::task::spawn("curlbrew execute", move || {
            let mut steps: Vec<UpgradeStep> = Vec::new();
            for (index, command) in commands.iter().enumerate() {
                if cancel.is_cancelled() {
                    break;
                }
                let _ = tx.send(BgEvent::Step {
                    generation,
                    index,
                    total,
                    summary: command.summary.clone(),
                });
                let runner: &dyn CommandRunning = if is_shell(&command.argv) {
                    shell.as_ref()
                } else {
                    direct.as_ref()
                };
                if let Some(step) = run_one(&tx, &cancel, runner, generation, command) {
                    steps.push(step);
                }
                if cancel.is_cancelled() {
                    break;
                }
            }
            let _ = tx.send(BgEvent::Executed { generation, steps });
            wake(waker);
        });
        if spawned.is_err() {
            self.is_busy = false;
            self.active_step_text = None;
            self.active_progress = None;
            self.fail("No se pudo lanzar la operación");
        }
    }

    /// Detiene la operación en curso y descarta lo que llegue tarde.
    pub fn cancel(&mut self) {
        self.cancel.cancel();
        self.generation = self.generation.wrapping_add(1);
        self.is_busy = false;
        self.active_progress = None;
        self.active_step_text = None;
        self.append_log("detenido", true);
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
            self.fail("Esta copia no se puede reemplazar. Muévela a Aplicaciones y ábrela desde ahí.");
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
            self.fail("Esta copia no se puede reemplazar. Muévela a Aplicaciones y ábrela desde ahí.");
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
