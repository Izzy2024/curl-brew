//! Trabajo en segundo plano: los mensajes que vuelven por el canal y la lectura de los gestores.
//!
//! Todo lo de aquí corre en hilos de [`rune::task`] o se llama desde ellos; nada toca la interfaz
//! directamente.

use std::sync::Arc;
use std::sync::mpsc::Sender;

use curlbrew_core::{
    AppRelease, CancelToken, CommandRunning, InstalledPackage, Locating, OperationEvent,
    PackageDetails, PackageProvider, PackageUpgrade, PlannedCommand, ProviderAvailability,
    RemotePackage, UpgradeStep,
};
use curlbrew_providers::{CurlCatalog, CurlInstallerStatus};
use rune::Waker;

use super::ProviderSnapshot;

/// Resultado de la lectura de un gestor.
pub(crate) struct Inventory {
    snapshot: ProviderSnapshot,
    packages: Vec<InstalledPackage>,
}

/// Mensajes que llegan del trabajo en segundo plano.
pub(crate) enum BgEvent {
    Inventory {
        generation: u64,
        snapshots: Vec<ProviderSnapshot>,
        packages: Vec<InstalledPackage>,
        installers: Vec<CurlInstallerStatus>,
    },
    Upgrades {
        generation: u64,
        upgrades: Vec<PackageUpgrade>,
    },
    Step {
        generation: u64,
        index: usize,
        total: usize,
        summary: String,
    },
    Command {
        generation: u64,
        event: OperationEvent,
    },
    Executed {
        generation: u64,
        steps: Vec<UpgradeStep>,
    },
    Details {
        generation: u64,
        package_id: String,
        result: Result<PackageDetails, String>,
    },
    Search {
        generation: u64,
        result: Result<Vec<RemotePackage>, String>,
    },
    AppUpdate {
        generation: u64,
        announce: bool,
        result: Result<Option<AppRelease>, String>,
    },
    AppUpdateInstalled {
        version: String,
        result: Result<(), String>,
    },
    Log {
        text: String,
        is_error: bool,
    },
}

/// Envoltorio con tamaño propio de un localizador compartido: [`CurlCatalog::status`] pide un
/// tipo genérico `Sized`, y un `dyn Locating` no lo es.
#[derive(Clone)]
struct SharedLocator(Arc<dyn Locating>);

impl Locating for SharedLocator {
    fn locate(&self, name: &str) -> Option<String> {
        self.0.locate(name)
    }
}

/// Lo mismo para un ejecutor compartido.
#[derive(Clone)]
struct SharedRunner(Arc<dyn CommandRunning>);

impl CommandRunning for SharedRunner {
    fn run_streaming(
        &self,
        command: &PlannedCommand,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(OperationEvent),
    ) {
        self.0.run_streaming(command, cancel, on_event);
    }
}

/// Corre un comando en streaming, reenviando su salida al registro, y devuelve su paso del lote.
///
/// `None` cuando el comando no llegó a terminar (cancelado a mitad): sin resultado no hay paso
/// que resumir.
pub(crate) fn run_one(
    tx: &Sender<BgEvent>,
    cancel: &CancelToken,
    runner: &dyn CommandRunning,
    generation: u64,
    command: &PlannedCommand,
) -> Option<UpgradeStep> {
    let _ = tx.send(BgEvent::Log {
        text: format!("$ {}", command.display()),
        is_error: false,
    });
    let _ = tx.send(BgEvent::Log {
        text: command.summary.clone(),
        is_error: false,
    });
    let mut failed = false;
    let mut saw_outcome = false;
    let mut output = String::new();
    runner.run_streaming(command, cancel, &mut |event| {
        match &event {
            OperationEvent::Started => {}
            OperationEvent::Stdout(text) | OperationEvent::Stderr(text) => {
                output.push_str(text);
            }
            OperationEvent::Finished(code) => {
                saw_outcome = true;
                failed = *code != 0;
            }
            OperationEvent::Failed(message) => {
                saw_outcome = true;
                failed = true;
                output.push_str(message);
            }
        }
        let _ = tx.send(BgEvent::Command { generation, event });
    });
    if !saw_outcome {
        return None;
    }
    Some(UpgradeStep::new(command.summary.clone(), failed, output))
}

pub(crate) fn is_shell(argv: &[String]) -> bool {
    argv.first().is_some_and(|first| {
        let name = std::path::Path::new(first)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(first);
        matches!(name, "zsh" | "bash" | "sh" | "dash")
    })
}

/// Despierta a la interfaz para que drene el canal.
pub(crate) fn wake(waker: Option<Waker>) {
    if let Some(waker) = waker {
        waker();
    }
}

/// Lee un gestor y devuelve su estado.
pub(crate) fn load_snapshot(provider: &dyn PackageProvider) -> Inventory {
    let availability = provider.availability();
    let mut packages = Vec::new();
    let mut load_error = None;
    if matches!(availability, ProviderAvailability::Available { .. }) {
        match provider.installed() {
            Ok(list) => packages = list,
            Err(failure) => {
                load_error = Some(failure.message.clone());
                packages = failure.partial;
            }
        }
    }
    packages.sort_by_key(|p| p.name.to_lowercase());
    Inventory {
        snapshot: ProviderSnapshot {
            id: provider.id(),
            name: provider.display_name().to_owned(),
            availability,
            package_count: packages.len(),
            load_error,
        },
        packages,
    }
}

pub(crate) type InventoryTriple = (
    Vec<ProviderSnapshot>,
    Vec<InstalledPackage>,
    Vec<CurlInstallerStatus>,
);

pub(crate) fn load_inventory(
    providers: &[Arc<dyn PackageProvider>],
    locator: Arc<dyn Locating>,
    runner: Arc<dyn CommandRunning>,
    home: &str,
    fixture: Option<&[CurlInstallerStatus]>,
) -> InventoryTriple {
    let mut snapshots = Vec::with_capacity(providers.len());
    let mut packages = Vec::new();
    for provider in providers {
        let inventory = load_snapshot(provider.as_ref());
        snapshots.push(inventory.snapshot);
        packages.extend(inventory.packages);
    }
    packages.sort_by_key(|p| p.name.to_lowercase());
    let installers = match fixture {
        Some(list) => list.to_vec(),
        None => CurlCatalog::status(&SharedLocator(locator), &SharedRunner(runner), home),
    };
    (snapshots, packages, installers)
}

pub(crate) fn load_upgrades(providers: &[Arc<dyn PackageProvider>], cancel: &CancelToken) -> Vec<PackageUpgrade> {
    let mut upgrades = Vec::new();
    for provider in providers {
        if cancel.is_cancelled() {
            break;
        }
        if !matches!(provider.availability(), ProviderAvailability::Available { .. }) {
            continue;
        }
        if let Ok(list) = provider.upgrades() {
            upgrades.extend(list);
        }
    }
    upgrades
}
