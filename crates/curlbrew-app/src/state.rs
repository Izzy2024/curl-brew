//! Estado de la aplicación y trabajo fuera del hilo de la interfaz.
//!
//! Port de `Sources/CurlbrewApp/AppModel.swift`. Dos reglas gobiernan este módulo:
//!
//! 1. **Ninguna acción ejecuta comandos.** `propose_*` solo rellena
//!    [`AppState::pending`]; [`AppState::start_execute`] es el único punto que corre algo, y
//!    siempre después de que la persona haya visto el comando exacto.
//! 2. **La interfaz nunca bloquea.** Inventarios, actualizaciones, búsquedas, detalles y
//!    ejecuciones ocurren en hilos de [`rune::task`] y vuelven como [`BgEvent`] por un canal
//!    `mpsc` que [`AppState::tick`] drena en cada fotograma. Un contador `generation` (y sus
//!    hermanos por tipo de trabajo) descarta respuestas de trabajos ya reemplazados, y un
//!    [`CancelToken`] avisa a los comandos en curso.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use curlbrew_core::{
    AppRelease, BinaryLocator, CancelToken, CommandRunning, DownloadProgress, InstalledPackage,
    Locating, OperationEvent, PackageDetails, PackageKind, PackageKindFilter, PackageOrdering,
    PackageProvider, PackageRef, PackageSort, PackageUpgrade, PlannedCommand, ProcessCommandRunner,
    ProgressParser, ProviderAvailability, ProviderFailure, ProviderId, RemotePackage, UpgradeBatch,
    UpgradeStep,
};
use curlbrew_providers::{
    AllowlistedShellRunner, CurlCatalog, CurlInstaller, CurlInstallerStatus, ProviderCatalog,
};
use rune::{TextEdit, Waker};
use rune_kit::shell::PaneState;

use crate::updater;

/// Sección de la barra lateral.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Section {
    /// Resumen: estado de cada gestor y actualizaciones pendientes.
    Overview,
    /// Un gestor concreto.
    Provider(ProviderId),
    /// Instaladores oficiales por `curl`.
    Installers,
}

impl Section {
    /// Título que muestra la barra de herramientas.
    pub fn title(&self, state: &AppState) -> String {
        match self {
            Self::Overview => "Resumen".to_owned(),
            Self::Provider(id) => state.display_name(id).to_owned(),
            Self::Installers => "Instaladores".to_owned(),
        }
    }
}

/// Estado de un gestor en la última lectura.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderSnapshot {
    pub id: ProviderId,
    pub name: String,
    pub availability: ProviderAvailability,
    pub package_count: usize,
    pub load_error: Option<String>,
}

impl ProviderSnapshot {
    pub fn is_available(&self) -> bool {
        matches!(self.availability, ProviderAvailability::Available { .. })
    }

    /// Línea corta de estado: versión y número de paquetes, o el motivo por el que falta.
    pub fn status_line(&self, upgrades: usize) -> String {
        match &self.availability {
            ProviderAvailability::Available { version, .. } => {
                let extra = if upgrades > 0 {
                    format!(" · {upgrades} con actualización")
                } else {
                    String::new()
                };
                format!("{version} · {} paquetes{extra}", self.package_count)
            }
            ProviderAvailability::Missing { expected_binary } => format!("No está {expected_binary}"),
            ProviderAvailability::Failed { message } => message.clone(),
        }
    }
}

/// Una línea del registro en vivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    pub text: String,
    pub is_error: bool,
    pub is_progress: bool,
}

/// Operación propuesta: los comandos exactos que se ejecutarían al confirmar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingOperation {
    pub title: String,
    pub commands: Vec<PlannedCommand>,
    pub warning: Option<String>,
}

impl PendingOperation {
    pub fn single(title: impl Into<String>, command: PlannedCommand, warning: Option<String>) -> Self {
        Self {
            title: title.into(),
            commands: vec![command],
            warning,
        }
    }

    pub fn batch(
        title: impl Into<String>,
        commands: Vec<PlannedCommand>,
        warning: Option<String>,
    ) -> Self {
        Self {
            title: title.into(),
            commands,
            warning,
        }
    }

    /// Texto del diálogo: un comando por línea.
    pub fn script(&self) -> String {
        self.commands
            .iter()
            .map(PlannedCommand::display)
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn is_batch(&self) -> bool {
        self.commands.len() > 1
    }
}

/// Aviso efímero que se muestra en la banda superior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusNotice {
    pub text: String,
    pub is_error: bool,
}

/// Resultado de la lectura de un gestor.
struct Inventory {
    snapshot: ProviderSnapshot,
    packages: Vec<InstalledPackage>,
}

/// Mensajes que llegan del trabajo en segundo plano.
enum BgEvent {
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

/// Nombre con el que AppKit guarda y repone el marco de la ventana.
pub const FRAME_KEY: &str = "Curlbrew";
/// Tope de líneas del registro, para que una sesión larga no crezca sin límite.
pub const LOG_LIMIT: usize = 2000;
/// Segundos que un aviso permanece en pantalla.
const NOTICE_SECONDS: f64 = 4.5;

/// Estado completo de la ventana.
pub struct AppState {
    // --- backends inyectados (producción o pruebas) ---
    providers: Vec<Arc<dyn PackageProvider>>,
    process_runner: Arc<dyn CommandRunning>,
    shell_runner: Arc<dyn CommandRunning>,
    locator: Arc<dyn Locating>,
    home: String,
    /// Catálogo de instaladores fijado por las escenas y las pruebas; en producción se lee del
    /// [`CurlCatalog`] real.
    installer_fixture: Option<Vec<CurlInstallerStatus>>,
    /// `true` en producción: el arranque lanza la primera lectura y busca actualización. Las
    /// escenas y las pruebas lo apagan porque ya traen sus datos leídos.
    autoload: bool,
    app_version: String,
    // --- datos ---
    pub snapshots: Vec<ProviderSnapshot>,
    pub packages: Vec<InstalledPackage>,
    pub upgrades_by_id: HashMap<String, PackageUpgrade>,
    pub installers: Vec<CurlInstallerStatus>,
    // --- filtros ---
    pub query: TextEdit,
    pub upgrades_only: bool,
    pub sort: PackageSort,
    pub kind_filter: PackageKindFilter,
    // --- navegación ---
    pub section: Section,
    pub installer_selection: Option<String>,
    pub sidebar: PaneState,
    // --- detalle del paquete ---
    pub selected_package_id: Option<String>,
    pub details: Option<PackageDetails>,
    pub detail_error: Option<String>,
    // --- registro ---
    pub log_lines: Vec<LogLine>,
    pub active_progress: Option<DownloadProgress>,
    pub active_step_text: Option<String>,
    pub is_busy: bool,
    pub is_checking_upgrades: bool,
    // --- confirmación ---
    pub pending: Option<PendingOperation>,
    // --- diálogo de instalación ---
    pub install_presented: bool,
    pub install_provider: Option<ProviderId>,
    pub install_query: TextEdit,
    pub install_results: Vec<RemotePackage>,
    pub install_error: Option<String>,
    pub install_busy: bool,
    // --- actualización de la app ---
    pub offered_update: Option<AppRelease>,
    pub is_checking_app_update: bool,
    pub is_updating_app: bool,
    pub app_update_presented: bool,
    // --- avisos ---
    pub notice: Option<StatusNotice>,
    pub error_message: Option<String>,
    // --- apariencia forzada por una escena ---
    pub force_dark: Option<bool>,
    // --- trabajo en segundo plano ---
    generation: u64,
    detail_generation: u64,
    install_generation: u64,
    update_generation: u64,
    cancel: CancelToken,
    sender: Sender<BgEvent>,
    events: Receiver<BgEvent>,
    waker: Option<Waker>,
    notice_ttl: Option<f64>,
    /// `true` una vez que AppKit ya recuerda el marco de la ventana.
    framed: bool,
}

impl AppState {
    /// Estado con backends inyectados: es el constructor que usan las escenas y las pruebas
    /// headless con gestores y ejecutores falsos.
    pub fn with_backends(
        providers: Vec<Arc<dyn PackageProvider>>,
        process_runner: Arc<dyn CommandRunning>,
        shell_runner: Arc<dyn CommandRunning>,
        locator: Arc<dyn Locating>,
    ) -> Self {
        let (sender, events) = mpsc::channel();
        let home = std::env::var("HOME").unwrap_or_default();
        Self {
            providers,
            process_runner,
            shell_runner,
            locator,
            home,
            installer_fixture: None,
            autoload: false,
            app_version: updater::current_version(),
            snapshots: Vec::new(),
            packages: Vec::new(),
            upgrades_by_id: HashMap::new(),
            installers: Vec::new(),
            query: TextEdit::new(""),
            upgrades_only: false,
            sort: PackageSort::UpdatesFirst,
            kind_filter: PackageKindFilter::All,
            section: Section::Overview,
            installer_selection: None,
            sidebar: PaneState::new(232.0).range(196.0, 340.0),
            selected_package_id: None,
            details: None,
            detail_error: None,
            log_lines: Vec::new(),
            active_progress: None,
            active_step_text: None,
            is_busy: false,
            is_checking_upgrades: false,
            pending: None,
            install_presented: false,
            install_provider: None,
            install_query: TextEdit::new(""),
            install_results: Vec::new(),
            install_error: None,
            install_busy: false,
            offered_update: None,
            is_checking_app_update: false,
            is_updating_app: false,
            app_update_presented: false,
            notice: None,
            error_message: None,
            force_dark: None,
            generation: 0,
            detail_generation: 0,
            install_generation: 0,
            update_generation: 0,
            cancel: CancelToken::new(),
            sender,
            events,
            waker: None,
            notice_ttl: None,
            framed: false,
        }
    }

    /// Fija el catálogo de instaladores que se usará en cada lectura (escenas y pruebas).
    pub fn with_installers(mut self, installers: Vec<CurlInstallerStatus>) -> Self {
        self.installer_fixture = Some(installers);
        self
    }

    /// Fija la versión mostrada de la app.
    pub fn with_version(mut self, version: impl Into<String>) -> Self {
        self.app_version = version.into();
        self
    }

    /// Estado real de la app: gestores, localizador y ejecutores del sistema.
    pub fn production() -> Self {
        let mut state = Self::production_backends();
        state.autoload = true;
        state
    }

    fn production_backends() -> Self {
        let locator = BinaryLocator::from_environment();
        let direct = ProcessCommandRunner::new(false);
        let shell = AllowlistedShellRunner::new(CurlCatalog::commands(), ProcessCommandRunner::new(true));
        let providers = ProviderCatalog::make_all(locator.clone(), direct);
        let providers = providers.into_iter().map(Arc::from).collect();
        Self::with_backends(
            providers,
            Arc::new(direct),
            Arc::new(shell),
            Arc::new(locator),
        )
    }

    /// Arranque del ciclo de vida: guarda el despertador y, solo en producción, lanza la primera
    /// lectura y la búsqueda de una release nueva.
    pub fn setup(&mut self, waker: Waker) {
        self.waker = Some(waker);
        if !self.autoload {
            return;
        }
        self.start_reload();
        self.check_for_app_update(false);
    }

    // --- consultas ---------------------------------------------------------------

    pub fn app_version(&self) -> &str {
        &self.app_version
    }

    pub fn is_dark(&self, system_dark: bool) -> bool {
        crate::theme::resolve_dark(self.force_dark, system_dark)
    }

    /// Identificadores y nombres de los gestores, en el orden del catálogo.
    pub fn entries(&self) -> Vec<(ProviderId, String)> {
        self.providers
            .iter()
            .map(|p| (p.id(), p.display_name().to_owned()))
            .collect()
    }

    /// Nombre del gestor. Un identificador desconocido cae al nombre que trajo su última
    /// lectura, o a una cadena vacía si nunca hubo ninguna.
    pub fn display_name(&self, id: &ProviderId) -> &str {
        if let Some(provider) = self.providers.iter().find(|p| p.id() == *id) {
            return provider.display_name();
        }
        self.snapshots
            .iter()
            .find(|snapshot| snapshot.id == *id)
            .map_or("", |snapshot| snapshot.name.as_str())
    }

    fn provider(&self, id: &ProviderId) -> Option<&Arc<dyn PackageProvider>> {
        self.providers.iter().find(|p| p.id() == *id)
    }

    fn provider_or_error(&self, id: &ProviderId) -> Result<&Arc<dyn PackageProvider>, String> {
        self.provider(id)
            .ok_or_else(|| format!("{} no está disponible", self.display_name(id)))
    }

    pub fn snapshot(&self, id: &ProviderId) -> Option<&ProviderSnapshot> {
        self.snapshots.iter().find(|s| s.id == *id)
    }

    pub fn is_available(&self, id: &ProviderId) -> bool {
        self.snapshot(id).is_some_and(ProviderSnapshot::is_available)
    }

    /// Paquetes de un gestor, ya filtrados y ordenados.
    pub fn packages_for(&self, id: &ProviderId) -> Vec<InstalledPackage> {
        let mine: Vec<InstalledPackage> = self
            .packages
            .iter()
            .filter(|p| p.provider == *id)
            .cloned()
            .collect();
        PackageOrdering::arrange(
            &mine,
            &self.query.text,
            &self.upgrades_by_id,
            self.upgrades_only,
            self.kind_filter,
            self.sort,
        )
    }

    /// Tipos presentes en un gestor, para no ofrecer filtros vacíos.
    pub fn kinds_for(&self, id: &ProviderId) -> Vec<PackageKind> {
        let mine: Vec<InstalledPackage> = self
            .packages
            .iter()
            .filter(|p| p.provider == *id)
            .cloned()
            .collect();
        PackageOrdering::kinds(&mine)
    }

    pub fn upgrade_count(&self, id: &ProviderId) -> usize {
        self.upgrades_by_id
            .values()
            .filter(|u| u.provider == *id)
            .count()
    }

    pub fn total_upgrade_count(&self) -> usize {
        self.upgrades_by_id.len()
    }

    /// Actualizaciones pendientes agrupadas por gestor, en el orden del catálogo.
    pub fn pending_upgrades(&self) -> Vec<(ProviderId, Vec<PackageUpgrade>)> {
        self.providers
            .iter()
            .filter_map(|provider| {
                let id = provider.id();
                let mut list: Vec<PackageUpgrade> = self
                    .upgrades_by_id
                    .values()
                    .filter(|u| u.provider == id)
                    .cloned()
                    .collect();
                if list.is_empty() {
                    return None;
                }
                list.sort_by_key(|u| u.name.to_lowercase());
                Some((id, list))
            })
            .collect()
    }

    pub fn upgrade_for(&self, package_id: &str) -> Option<&PackageUpgrade> {
        self.upgrades_by_id.get(package_id)
    }

    pub fn selected_package(&self) -> Option<&InstalledPackage> {
        let id = self.selected_package_id.as_deref()?;
        self.packages.iter().find(|p| p.id == id)
    }

    pub fn selected_installer(&self) -> Option<&CurlInstallerStatus> {
        let id = self.installer_selection.as_deref()?;
        self.installers.iter().find(|s| s.id() == id)
    }

    pub fn log_text(&self) -> String {
        self.log_lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Comando que ejecutaría una acción, para el panel de detalle.
    pub fn preview(&self, package: &InstalledPackage, upgrade: bool) -> Option<String> {
        let provider = self.provider(&package.provider)?;
        let command = if upgrade {
            provider.plan_upgrade(Some(package))
        } else {
            provider.plan_uninstall(package)
        };
        command.map(|c| c.display())
    }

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

    // --- ciclo de fotograma ------------------------------------------------------

    /// Entrada de `AppSpec::poll`: drena el trabajo en segundo plano y los avisos con temporizador.
    /// Devuelve `true` cuando algo visible cambió.
    pub fn tick(s: &mut Self, t: f64, tx: &mut rune::Tx) -> bool {
        // AppKit necesita un par de fotogramas antes de poder guardar el marco; se reintenta
        // hasta que lo acepta y luego no vuelve a costar nada.
        if !s.framed {
            s.framed = rune_mac::remember_frame(FRAME_KEY);
        }
        s.drain(t, tx)
    }

    fn drain(&mut self, t: f64, tx: &mut rune::Tx) -> bool {
        let mut changed = false;
        while let Ok(event) = self.events.try_recv() {
            changed |= self.handle(event, tx);
        }
        if let Some(notice) = &self.notice {
            let _ = notice;
            if self.notice_ttl.is_none() {
                self.notice_ttl = Some(t + NOTICE_SECONDS);
            }
        }
        if let Some(ttl) = self.notice_ttl
            && t >= ttl
        {
            self.notice = None;
            self.notice_ttl = None;
            changed = true;
        }
        changed
    }

    fn handle(&mut self, event: BgEvent, tx: &mut rune::Tx) -> bool {
        match event {
            BgEvent::Inventory {
                generation,
                snapshots,
                packages,
                installers,
            } => {
                if generation != self.generation {
                    return false;
                }
                self.snapshots = snapshots;
                self.packages = packages;
                self.installers = installers;
                if self.installer_selection.is_none() {
                    self.installer_selection = self.installers.first().map(|s| s.id().to_owned());
                }
                if let Some(id) = self.selected_package_id.clone()
                    && !self.packages.iter().any(|p| p.id == id)
                {
                    self.select(None);
                }
                self.is_busy = false;
                self.is_checking_upgrades = true;
                true
            }
            BgEvent::Upgrades {
                generation,
                upgrades,
            } => {
                if generation != self.generation {
                    return false;
                }
                self.upgrades_by_id = upgrades.into_iter().map(|u| (u.id.clone(), u)).collect();
                self.is_checking_upgrades = false;
                true
            }
            BgEvent::Step {
                generation,
                index,
                total,
                summary,
            } => {
                if generation != self.generation {
                    return false;
                }
                self.active_step_text = (total > 1).then(|| format!("Paso {} de {total}", index + 1));
                self.active_progress = Some(DownloadProgress::new(summary));
                true
            }
            BgEvent::Command { generation, event } => {
                if generation != self.generation {
                    return false;
                }
                match event {
                    OperationEvent::Started => false,
                    OperationEvent::Stdout(text) => {
                        self.ingest_output(&text, false);
                        true
                    }
                    OperationEvent::Stderr(text) => {
                        self.ingest_output(&text, true);
                        true
                    }
                    OperationEvent::Finished(code) => {
                        self.append_log(&format!("terminó con código {code}"), code != 0);
                        true
                    }
                    OperationEvent::Failed(message) => {
                        self.append_log(&message, true);
                        true
                    }
                }
            }
            BgEvent::Executed { generation, steps } => {
                if generation != self.generation {
                    return false;
                }
                self.active_progress = None;
                self.active_step_text = None;
                self.is_busy = false;
                if !steps.is_empty() {
                    let report = UpgradeBatch::report(&steps);
                    self.show_notice(report.notice(), !report.failed_summaries.is_empty());
                    if report.failed_summaries.is_empty() {
                        if !report.succeeded_summaries.is_empty() {
                            self.append_log("actualizado sin incidencias", false);
                        }
                    } else if steps.len() > 1 {
                        self.append_log(
                            &format!(
                                "sin actualizar: {}",
                                report.failed_summaries.join(", ")
                            ),
                            true,
                        );
                    }
                    if let Some(hint) = report.cache_hint {
                        self.append_log(&hint, true);
                    }
                }
                self.start_reload();
                true
            }
            BgEvent::Details {
                generation,
                package_id,
                result,
            } => {
                if generation != self.detail_generation
                    || self.selected_package_id.as_deref() != Some(package_id.as_str())
                {
                    return false;
                }
                match result {
                    Ok(details) => self.details = Some(details),
                    Err(message) => self.detail_error = Some(message),
                }
                true
            }
            BgEvent::Search { generation, result } => {
                if generation != self.install_generation {
                    return false;
                }
                self.install_busy = false;
                match result {
                    Ok(results) => {
                        if results.is_empty() {
                            self.install_error = Some("Sin resultados".to_owned());
                        }
                        self.install_results = results;
                    }
                    Err(message) => {
                        self.install_results.clear();
                        self.install_error = Some(message);
                    }
                }
                true
            }
            BgEvent::AppUpdate {
                generation,
                announce,
                result,
            } => {
                if generation != self.update_generation {
                    return false;
                }
                self.is_checking_app_update = false;
                match result {
                    Ok(release) => {
                        self.offered_update = release.clone();
                        if let Some(release) = release {
                            self.show_notice(
                                format!("Curlbrew {} está disponible", release.version),
                                false,
                            );
                        } else if announce {
                            let version = self.app_version.clone();
                            self.show_notice(format!("Curlbrew {version} está al día"), false);
                        }
                    }
                    Err(message) => {
                        if announce {
                            self.fail(message);
                        }
                    }
                }
                true
            }
            BgEvent::AppUpdateInstalled { version, result } => {
                self.is_updating_app = false;
                match result {
                    Ok(()) => {
                        self.append_log(
                            &format!("Lista Curlbrew {version}. Se vuelve a abrir."),
                            false,
                        );
                        tx.quit();
                    }
                    Err(message) => self.fail(message),
                }
                true
            }
            BgEvent::Log { text, is_error } => {
                self.append_log(&text, is_error);
                true
            }
        }
    }

    /// Parte el texto de un comando en líneas de registro, reconociendo el progreso de descarga.
    fn ingest_output(&mut self, text: &str, is_stderr: bool) {
        for segment in ProgressParser::split_segments(text) {
            match ProgressParser::parse(&segment) {
                Some(parsed) => {
                    if parsed.fraction.is_some() || parsed.transferred_text.is_some() {
                        self.active_progress = Some(parsed.clone());
                    } else if let Some(current) = &mut self.active_progress
                        && !current.is_finished
                    {
                        current.label.clone_from(&parsed.label);
                    } else {
                        self.active_progress = Some(parsed.clone());
                    }
                    if parsed.cli_bar_line.is_empty() {
                        self.append_log_line(segment, false);
                    } else {
                        self.upsert_progress_log(parsed.cli_bar_line, parsed.is_finished);
                    }
                }
                None => {
                    let is_error = is_stderr && !ProgressParser::is_non_error_stderr(&segment);
                    self.append_log_line(segment, is_error);
                }
            }
        }
    }
}

/// Corre un comando en streaming, reenviando su salida al registro, y devuelve su paso del lote.
///
/// `None` cuando el comando no llegó a terminar (cancelado a mitad): sin resultado no hay paso
/// que resumir.
fn run_one(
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

fn is_shell(argv: &[String]) -> bool {
    argv.first().is_some_and(|first| {
        let name = std::path::Path::new(first)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(first);
        matches!(name, "zsh" | "bash" | "sh" | "dash")
    })
}

/// Despierta a la interfaz para que drene el canal.
fn wake(waker: Option<Waker>) {
    if let Some(waker) = waker {
        waker();
    }
}

/// Lee un gestor y devuelve su estado.
fn load_snapshot(provider: &dyn PackageProvider) -> Inventory {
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

type InventoryTriple = (
    Vec<ProviderSnapshot>,
    Vec<InstalledPackage>,
    Vec<CurlInstallerStatus>,
);

fn load_inventory(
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

fn load_upgrades(providers: &[Arc<dyn PackageProvider>], cancel: &CancelToken) -> Vec<PackageUpgrade> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_state() -> AppState {
        crate::demo::demo().state
    }

    #[test]
    fn the_log_stops_at_two_thousand_lines() {
        let mut state = demo_state();
        for i in 0..(LOG_LIMIT + 250) {
            state.append_log_line(format!("línea {i}"), false);
        }
        assert_eq!(state.log_lines.len(), LOG_LIMIT);
        assert_eq!(state.log_lines[0].text, format!("línea {}", 250));

        state.clear_log();
        assert!(state.log_lines.is_empty());
        assert!(state.log_text().is_empty());
    }

    #[test]
    fn progress_rewrites_the_last_line_until_it_finishes() {
        let mut state = demo_state();
        state.upsert_progress_log(" 42%".to_owned(), false);
        state.upsert_progress_log(" 78%".to_owned(), false);
        assert_eq!(state.log_lines.len(), 1);
        assert!(state.log_lines[0].is_progress);
        state.upsert_progress_log("100%".to_owned(), true);
        assert_eq!(state.log_lines.len(), 1);
        assert!(!state.log_lines[0].is_progress);
        state.upsert_progress_log("otra descarga".to_owned(), false);
        assert_eq!(state.log_lines.len(), 2);
    }

    #[test]
    fn proposing_only_fills_the_pending_operation() {
        let mut state = demo_state();
        let btop = state
            .packages
            .iter()
            .find(|p| p.name == "btop")
            .cloned()
            .expect("btop en la demo");
        assert!(state.pending.is_none());
        state.propose_upgrade(&btop);
        let pending = state.pending.as_ref().expect("propuesta creada");
        assert_eq!(pending.script(), "brew upgrade btop");
        assert!(!pending.is_batch());
        state.cancel_pending();
        assert!(state.pending.is_none());
    }

    #[test]
    fn upgrade_all_batches_one_command_per_package_sorted_by_name() {
        let mut state = demo_state();
        state.propose_upgrade_all(&ProviderId::homebrew());
        let pending = state.pending.as_ref().expect("lote propuesto");
        assert!(pending.is_batch());
        assert_eq!(pending.script(), "brew upgrade btop\nbrew upgrade ffmpeg");
        assert!(pending.warning.is_some());
    }

    #[test]
    fn a_missing_manager_reports_instead_of_panicking() {
        let mut state = demo_state();
        let ghost = ProviderId::new("no-existe");
        state.propose_upgrade_all(&ghost);
        assert!(state.pending.is_none());
        assert!(state.error_message.is_some());
        state.dismiss_error();
        assert!(state.error_message.is_none());
    }
}
