//! Modelos de la ventana: secciones, instantáneas de cada gestor, registro y operaciones
//! propuestas.
//!
//! Son datos puros: no saben nada de hilos ni de Rune, solo describen lo que la interfaz pinta.

use curlbrew_core::{PlannedCommand, ProviderAvailability, ProviderId};

use super::AppState;

/// Apariencia elegida por la persona; `System` sigue al sistema operativo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn next(self) -> Self {
        match self {
            Self::System => Self::Light,
            Self::Light => Self::Dark,
            Self::Dark => Self::System,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "Sistema",
            Self::Light => "Claro",
            Self::Dark => "Oscuro",
        }
    }
}

/// Estado de instalación usado por los filtros de la sección de instaladores.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum InstallerFilter {
    #[default]
    All,
    Installed,
    Missing,
}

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

/// Nombre con el que AppKit guarda y repone el marco de la ventana.
pub const FRAME_KEY: &str = "Curlbrew";
/// Tope de líneas del registro, para que una sesión larga no crezca sin límite.
pub const LOG_LIMIT: usize = 2000;
/// Segundos que un aviso permanece en pantalla.
pub(crate) const NOTICE_SECONDS: f64 = 4.5;
