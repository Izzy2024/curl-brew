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

mod actions;
mod backend;
mod events;
mod model;
mod operations;
mod queries;

pub(crate) use backend::BgEvent;
pub(crate) use model::NOTICE_SECONDS;
pub use model::{
    FRAME_KEY, LOG_LIMIT, LogLine, PendingOperation, ProviderSnapshot, Section, StatusNotice,
};

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use curlbrew_core::{
    AppRelease, BinaryLocator, CancelToken, CommandRunning, DownloadProgress, InstalledPackage,
    Locating, PackageDetails, PackageKindFilter, PackageProvider, PackageSort, PackageUpgrade,
    ProcessCommandRunner, ProviderId, RemotePackage,
};
use curlbrew_providers::{
    AllowlistedShellRunner, CurlCatalog, CurlInstallerStatus, ProviderCatalog,
};
use rune::{TextEdit, Waker};
use rune_kit::shell::PaneState;

use crate::updater;
use crate::views::title_fx;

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
    /// La entrada del nombre de la app en el estado vacío; ver [`crate::views::title_fx`].
    pub title_fx: title_fx::TitleFx,
    /// Reloj del último fotograma (`AppState::tick`). Lo usa la vista para situar el salto de la
    /// bolita, que se calcula desde el tiempo transcurrido y no desde el número de frames.
    pub clock: f64,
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
    /// `true` cuando la ilustración de fondo está visible detrás de la interfaz.
    pub show_background: bool,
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
            title_fx: title_fx::TitleFx::default(),
            clock: 0.0,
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
            show_background: true,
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
        state.show_background = load_show_background(&state.home);
        state
    }

    fn production_backends() -> Self {
        let locator = BinaryLocator::from_environment();
        let direct = ProcessCommandRunner::new(false);
        let shell =
            AllowlistedShellRunner::new(CurlCatalog::commands(), ProcessCommandRunner::new(true));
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
}

/// Preferencias mínimas de apariencia guardadas en `~/.config/curlbrew/preferences.json`.
#[derive(serde::Serialize, serde::Deserialize)]
struct Preferences {
    show_background: bool,
}

fn preferences_path(home: &str) -> Option<std::path::PathBuf> {
    (!home.is_empty()).then(|| {
        std::path::PathBuf::from(home)
            .join(".config")
            .join("curlbrew")
            .join("preferences.json")
    })
}

fn load_show_background(home: &str) -> bool {
    let Some(path) = preferences_path(home) else {
        return true;
    };
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Preferences>(&raw).ok())
        .is_none_or(|prefs| prefs.show_background)
}

/// Guarda la preferencia de fondo y reporta si el disco la aceptó.
///
/// Escribe a un archivo temporal y lo renombra: una escritura truncada (o un corte de energía
/// a mitad) dejaría un JSON inválido que `load_show_background` degrada a "activado" para
/// siempre, ocultando la preferencia real del usuario.
pub(super) fn save_show_background(home: &str, show_background: bool) -> bool {
    let Some(path) = preferences_path(home) else {
        return false;
    };
    if let Some(parent) = path.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    let Ok(json) = serde_json::to_string_pretty(&Preferences { show_background }) else {
        return false;
    };
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, json).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    true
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
