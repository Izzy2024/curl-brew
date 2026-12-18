//! Consultas sobre el estado: lo que las vistas leen para pintarse.

use std::sync::Arc;

use curlbrew_core::{
    InstalledPackage, PackageKind, PackageOrdering, PackageProvider, PackageUpgrade, ProviderId,
};
use curlbrew_providers::{CurlInstallerStatus, CurlPresence};

use super::{AppState, InstallerFilter, ProviderSnapshot, ThemeMode};

impl AppState {
    // --- consultas ---------------------------------------------------------------

    pub fn app_version(&self) -> &str {
        &self.app_version
    }

    pub fn is_dark(&self, system_dark: bool) -> bool {
        if let Some(dark) = self.force_dark {
            return dark;
        }
        match self.theme_mode {
            ThemeMode::System => system_dark,
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
        }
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

    pub(crate) fn provider(&self, id: &ProviderId) -> Option<&Arc<dyn PackageProvider>> {
        self.providers.iter().find(|p| p.id() == *id)
    }

    pub(crate) fn provider_or_error(&self, id: &ProviderId) -> Result<&Arc<dyn PackageProvider>, String> {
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

    /// Instaladores que coinciden con el texto y el estado seleccionados.
    pub fn filtered_installers(&self) -> Vec<&CurlInstallerStatus> {
        let query = self.installer_query.text.trim().to_lowercase();
        self.installers
            .iter()
            .filter(|status| {
                let presence_matches = match self.installer_filter {
                    InstallerFilter::All => true,
                    InstallerFilter::Installed => {
                        matches!(&status.presence, CurlPresence::Installed { .. })
                    }
                    InstallerFilter::Missing => {
                        matches!(&status.presence, CurlPresence::Missing)
                    }
                };
                if !presence_matches {
                    return false;
                }
                query.is_empty()
                    || [
                        status.installer.name.as_str(),
                        status.installer.summary.as_str(),
                        status.installer.command.as_str(),
                    ]
                    .into_iter()
                    .any(|text| text.to_lowercase().contains(&query))
            })
            .collect()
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
}
