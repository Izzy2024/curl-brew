//! Upgrade batch summary and npm cache permission hint.
//!
//! Stubbed contract; full implementation and tests owned by Lane 1 (`lane-core`).

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpgradeStep {
    pub summary: String,
    pub failed: bool,
    pub output: String,
}

impl UpgradeStep {
    pub fn new(summary: impl Into<String>, failed: bool, output: impl Into<String>) -> Self {
        Self {
            summary: summary.into(),
            failed,
            output: output.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpgradeBatchReport {
    pub succeeded_summaries: Vec<String>,
    pub failed_summaries: Vec<String>,
    pub cache_hint: Option<String>,
}

impl UpgradeBatchReport {
    pub fn notice(&self) -> String {
        let total = self.succeeded_summaries.len() + self.failed_summaries.len();
        if total == 0 {
            return String::new();
        }
        if self.failed_summaries.is_empty() {
            if let [only] = self.succeeded_summaries.as_slice() {
                return format!("Listo · {only}");
            }
            return format!("Listo · {} actualizaciones", self.succeeded_summaries.len());
        }
        if self.succeeded_summaries.is_empty() {
            if let [only] = self.failed_summaries.as_slice() {
                return format!("Falló · {only}");
            }
            return format!("Fallaron las {} actualizaciones", self.failed_summaries.len());
        }
        format!(
            "Actualizadas {} de {total}. Las demás siguen pendientes.",
            self.succeeded_summaries.len()
        )
    }
}

pub struct UpgradeBatch;

impl UpgradeBatch {
    pub const CACHE_HINT: &'static str = "npm no puede escribir en ~/.npm (EACCES). Hay entradas de la caché que son de root, a menudo por un sudo npm. Los demás paquetes se intentan igual. En Terminal: sudo chown -R \"$(whoami)\" ~/.npm";

    pub fn report(steps: &[UpgradeStep]) -> UpgradeBatchReport {
        UpgradeBatchReport {
            succeeded_summaries: steps
                .iter()
                .filter(|s| !s.failed)
                .map(|s| s.summary.clone())
                .collect(),
            failed_summaries: steps
                .iter()
                .filter(|s| s.failed)
                .map(|s| s.summary.clone())
                .collect(),
            cache_hint: steps
                .iter()
                .any(|s| s.failed && Self::is_cache_permission(&s.output))
                .then(|| Self::CACHE_HINT.to_owned()),
        }
    }

    pub fn is_cache_permission(text: &str) -> bool {
        let lower = text.to_lowercase();
        lower.contains("eacces") && (lower.contains("_cacache") || lower.contains(".npm"))
    }
}
