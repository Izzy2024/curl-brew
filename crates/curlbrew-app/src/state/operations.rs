//! Operaciones propuestas y su ejecución.
//!
//! Aquí vive la regla de seguridad invariable: `propose_*` solo rellena
//! [`AppState::pending`](super::AppState::pending) —nunca lanza nada— y [`AppState::start_execute`]
//! es el único punto que corre comandos, siempre después de que se hayan visto.

use std::sync::Arc;

use curlbrew_core::{
    CancelToken, CommandRunning, InstalledPackage, PackageRef, PackageUpgrade, ProviderId,
    UpgradeStep,
};
use curlbrew_providers::{CurlCatalog, CurlInstaller};

use super::backend::{BgEvent, is_shell, run_one, wake};
use super::{AppState, PendingOperation};

impl AppState {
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

    /// Propone actualizar de golpe todas las actualizaciones pendientes de todos los gestores,
    /// manteniendo un comando por paquete para que un fallo no aborte el resto.
    pub fn propose_upgrade_all_managers(&mut self) {
        let mut commands = Vec::new();
        for (provider_id, upgrades) in self.pending_upgrades() {
            let Ok(p) = self.provider_or_error(&provider_id) else {
                continue;
            };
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
            commands.extend(p.plan_upgrade_commands(&packages));
        }
        if commands.is_empty() {
            self.fail("No hay actualizaciones pendientes");
            return;
        }
        let warning = (commands.len() > 1).then(|| {
            "Si un paquete falla, se continúa con el siguiente.".to_owned()
        });
        let title = if commands.len() == 1 {
            "Actualizar todo (1 paquete)".to_owned()
        } else {
            format!("Actualizar todo ({} paquetes)", commands.len())
        };
        self.pending = Some(PendingOperation::batch(title, commands, warning));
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
}
