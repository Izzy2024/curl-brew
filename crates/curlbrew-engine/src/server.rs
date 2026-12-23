//! Stateful engine: scan streaming, server-side re-planning, guarded execution and cancellation.
//!
//! The reader loop in `main` stays responsive because [`EngineServer::handle`] moves `scan` and
//! `execute` onto a background thread and keeps the [`CancelToken`] reachable for `cancel`.

use crate::protocol::{
    Action, CommandDto, DetailsDto, Event, EventBody, InstallerDto, PackageDto, ProgressDto,
    ProviderSnapshotDto, RemotePackageDto, Request, SecretText, UpgradeDto,
};
use curlbrew_core::{
    BinaryLocator, CancelToken, CommandDefaults, CommandRunning, InstalledPackage, OperationEvent,
    PackageKind, PackageName, PackageProvider, PackageRef, PackageUpgrade, PlannedCommand,
    ProcessCommandRunner, ProgressParser, ProviderAvailability, ProviderId, package_identity,
};
use curlbrew_providers::{
    AllowlistedShellRunner, CurlCatalog, CurlInstaller, CurlInstallerStatus, ProviderCatalog,
};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

/// Error emitted when an elevated plan needs `sudo` authentication before any step starts.
pub const SUDO_AUTH_REQUIRED_ERROR: &str = "Se requiere contraseña de administrador (sudo). Ejecuta «sudo -v» en tu terminal o introduce tu contraseña en Curlbrew.";

/// Error emitted when the supplied `sudo` password is rejected by `sudo -S -v`.
pub const SUDO_AUTH_FAILED_ERROR: &str = "Contraseña de administrador incorrecta (sudo).";

/// Newline-terminated secret buffer that zeroes its bytes on drop (without `unsafe`).
struct SecretLine(Vec<u8>);

impl SecretLine {
    fn from_secret(secret: &SecretText) -> Self {
        let raw = secret.as_bytes();
        let mut bytes = Vec::with_capacity(raw.len() + 1);
        bytes.extend_from_slice(raw);
        if !bytes.ends_with(b"\n") {
            bytes.push(b'\n');
        }
        Self(bytes)
    }

    fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for SecretLine {
    fn drop(&mut self) {
        self.0.fill(0);
        self.0.clear();
    }
}

/// Where serialized events go. `main` writes them to a `Mutex<Stdout>`; tests collect them.
pub type EventSink = Arc<dyn Fn(Event) + Send + Sync>;

/// Produces the installer catalog rows, probing the filesystem in production and fixed data in
/// tests.
pub type InstallerSource = Box<dyn Fn() -> Vec<CurlInstallerStatus> + Send + Sync>;

/// Which runner executes a planned step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Executor {
    /// A package manager: argv-only [`ProcessCommandRunner`].
    Provider,
    /// A catalog installer: `/bin/zsh -lc <script>` behind [`AllowlistedShellRunner`].
    Shell,
}

/// One planned command plus the runner allowed to execute it.
#[derive(Debug, Clone)]
struct Step {
    command: PlannedCommand,
    executor: Executor,
}

/// A fully resolved plan, ready to be shown or verified and executed.
#[derive(Debug, Clone)]
struct PlanData {
    title: String,
    warning: Option<String>,
    steps: Vec<Step>,
}

impl PlanData {
    fn single(
        title: String,
        command: PlannedCommand,
        executor: Executor,
        warning: Option<String>,
    ) -> Self {
        Self {
            title,
            warning,
            steps: vec![Step {
                command,
                executor,
            }],
        }
    }
}

/// Cached inventory so `plan`/`execute` can resolve an [`InstalledPackage`] by identity.
#[derive(Debug, Default)]
struct EngineState {
    installed: Vec<InstalledPackage>,
    upgrades: Vec<PackageUpgrade>,
    installers: Vec<CurlInstallerStatus>,
}

/// The scan or execution currently allowed to run.
struct ActiveOperation {
    token: CancelToken,
    finished: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

/// The stateful engine.
pub struct EngineServer {
    providers: Vec<Box<dyn PackageProvider>>,
    installer_source: InstallerSource,
    provider_runner: Arc<dyn CommandRunning>,
    shell_runner: Arc<dyn CommandRunning>,
    sink: EventSink,
    version: String,
    state: Mutex<EngineState>,
    active: Mutex<Option<ActiveOperation>>,
}

impl EngineServer {
    /// Builds an engine from explicit parts (used by tests and by [`Self::standard`]).
    pub fn new(
        providers: Vec<Box<dyn PackageProvider>>,
        installer_source: InstallerSource,
        provider_runner: Arc<dyn CommandRunning>,
        shell_runner: Arc<dyn CommandRunning>,
        sink: EventSink,
    ) -> Self {
        Self {
            providers,
            installer_source,
            provider_runner,
            shell_runner,
            sink,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            state: Mutex::new(EngineState::default()),
            active: Mutex::new(None),
        }
    }

    /// Production engine: real provider catalog, real installer probes and the argv-only runners.
    pub fn standard(sink: EventSink) -> Self {
        let locator = BinaryLocator::from_environment();
        let providers =
            ProviderCatalog::make_all(locator.clone(), ProcessCommandRunner::default());
        let home = std::env::var("HOME").unwrap_or_default();
        let installer_source: InstallerSource = Box::new(move || {
            CurlCatalog::status(&locator, &ProcessCommandRunner::default(), &home)
        });
        let shell = AllowlistedShellRunner::new(
            CurlCatalog::commands(),
            ProcessCommandRunner::new(true),
        );
        Self::new(
            providers,
            installer_source,
            Arc::new(ProcessCommandRunner::default()),
            Arc::new(shell),
            sink,
        )
    }

    /// Handles one request. `scan` and `execute` return immediately and stream events from a
    /// worker thread; `hello`, `plan`, `details`, `search` answer inline.
    pub fn handle(self: &Arc<Self>, request: Request) {
        match request {
            Request::Hello { id } => {
                let providers = self
                    .providers
                    .iter()
                    .map(|provider| provider.id().to_string())
                    .collect();
                self.emit(
                    Some(id),
                    EventBody::Hello {
                        version: self.version.clone(),
                        providers,
                    },
                );
            }
            Request::Cancel { .. } => self.cancel_active(),
            Request::Scan { id } => {
                self.start_operation(id, move |server, token| server.run_scan(id, token));
            }
            Request::Execute {
                id,
                action,
                expected_commands,
                dry_run,
            } => {
                self.start_operation(id, move |server, token| {
                    server.run_execute(id, &action, &expected_commands, dry_run, None, token);
                });
            }
            Request::ExecuteSudo {
                id,
                action,
                expected_commands,
                dry_run,
                sudo_password,
            } => {
                self.start_operation(id, move |server, token| {
                    server.run_execute(
                        id,
                        &action,
                        &expected_commands,
                        dry_run,
                        Some(sudo_password),
                        token,
                    );
                });
            }
            Request::Plan { id, action } => self.respond_plan(id, &action),
            Request::Details {
                id,
                provider,
                kind,
                name,
            } => self.respond_details(id, &provider, kind, &name),
            Request::Search { id, provider, query } => {
                self.respond_search(id, &provider, &query);
            }
        }
    }

    /// Ends the active operation, waiting for its worker.
    pub fn shutdown(&self) {
        let operation = self.lock_active().take();
        if let Some(operation) = operation {
            if !operation.finished.load(Ordering::SeqCst) {
                operation.token.cancel();
            }
            if let Some(handle) = operation.handle {
                let _ = handle.join();
            }
        }
    }

    /// Emits an `error` event; used by `main` for malformed input.
    pub fn emit_error(&self, id: Option<u64>, message: impl Into<String>) {
        self.emit(
            id,
            EventBody::Error {
                message: message.into(),
            },
        );
    }

    // --- event plumbing ---------------------------------------------------------------

    fn emit(&self, id: Option<u64>, body: EventBody) {
        (self.sink)(Event::new(id, body));
    }

    fn fail(&self, id: Option<u64>, message: impl Into<String>) {
        self.emit(id, EventBody::Error { message: message.into() });
    }

    fn scan_progress(&self, id: u64, stage: &str, current: &str) {
        self.emit(
            Some(id),
            EventBody::ScanProgress {
                stage: stage.to_owned(),
                current: current.to_owned(),
            },
        );
    }

    fn lock_state(&self) -> MutexGuard<'_, EngineState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn lock_active(&self) -> MutexGuard<'_, Option<ActiveOperation>> {
        self.active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    // --- concurrency ------------------------------------------------------------------

    /// Reserves the single operation slot, returning the "finished" flag shared with the worker.
    fn reserve(&self, token: &CancelToken) -> Option<Arc<AtomicBool>> {
        let mut active = self.lock_active();
        if let Some(operation) = active.as_ref()
            && !operation.finished.load(Ordering::SeqCst)
        {
            return None;
        }
        let finished = Arc::new(AtomicBool::new(false));
        *active = Some(ActiveOperation {
            token: token.clone(),
            finished: Arc::clone(&finished),
            handle: None,
        });
        Some(finished)
    }

    fn attach_handle(&self, finished: &Arc<AtomicBool>, handle: JoinHandle<()>) {
        if let Some(operation) = self.lock_active().as_mut()
            && Arc::ptr_eq(&operation.finished, finished)
        {
            operation.handle = Some(handle);
        }
    }

    fn cancel_active(&self) {
        if let Some(operation) = self.lock_active().as_ref()
            && !operation.finished.load(Ordering::SeqCst)
        {
            operation.token.cancel();
        }
    }

    fn start_operation<F>(self: &Arc<Self>, id: u64, work: F)
    where
        F: FnOnce(&Arc<Self>, &CancelToken) + Send + 'static,
    {
        let token = CancelToken::new();
        let Some(finished) = self.reserve(&token) else {
            self.fail(Some(id), "ya hay una operación en curso");
            return;
        };
        let server = Arc::clone(self);
        let worker_token = token.clone();
        let worker_finished = Arc::clone(&finished);
        let handle = std::thread::spawn(move || {
            work(&server, &worker_token);
            worker_finished.store(true, Ordering::SeqCst);
        });
        self.attach_handle(&finished, handle);
    }

    // --- scan -------------------------------------------------------------------------

    fn run_scan(&self, id: u64, token: &CancelToken) {
        let mut installed: Vec<InstalledPackage> = Vec::new();
        let mut availabilities: Vec<ProviderAvailability> = Vec::new();
        let mut cancelled = false;

        for provider in &self.providers {
            if token.is_cancelled() {
                cancelled = true;
                break;
            }
            let provider_id = provider.id();
            self.scan_progress(id, "providers", &provider_id.to_string());
            let availability = provider.availability();
            let (items, load_error) = match provider.installed() {
                Ok(items) => (items, None),
                Err(failure) => (failure.partial, Some(failure.message)),
            };
            let packages: Vec<PackageDto> = items.iter().map(PackageDto::from).collect();
            let snapshot = ProviderSnapshotDto::new(
                &provider_id,
                provider.display_name(),
                &availability,
                packages.len(),
                load_error,
            );
            self.emit(Some(id), EventBody::ProviderSnapshot { snapshot });
            self.emit(
                Some(id),
                EventBody::Packages {
                    provider: provider_id.to_string(),
                    items: packages,
                },
            );
            installed.extend(items);
            availabilities.push(availability);
        }

        if token.is_cancelled() {
            cancelled = true;
        }

        if !cancelled {
            self.scan_progress(id, "installers", "catalog");
            let statuses = (self.installer_source)();
            let items: Vec<InstallerDto> = statuses.iter().map(InstallerDto::from).collect();
            self.emit(Some(id), EventBody::Installers { items });
            self.lock_state().installers = statuses;
        }

        let mut upgrades: Vec<PackageUpgrade> = Vec::new();
        if !cancelled {
            for (provider, availability) in self.providers.iter().zip(availabilities.iter()) {
                if token.is_cancelled() {
                    cancelled = true;
                    break;
                }
                if !matches!(availability, ProviderAvailability::Available { .. }) {
                    continue;
                }
                self.scan_progress(id, "upgrades", &provider.id().to_string());
                if let Ok(items) = provider.upgrades() {
                    upgrades.extend(items);
                }
            }
        }

        if !cancelled {
            let items: Vec<UpgradeDto> = upgrades.iter().map(UpgradeDto::from).collect();
            self.emit(Some(id), EventBody::Upgrades { items });
        }

        {
            let mut state = self.lock_state();
            state.installed = installed;
            state.upgrades = upgrades;
        }
        self.emit(Some(id), EventBody::ScanDone { cancelled });
    }

    // --- planning ---------------------------------------------------------------------

    fn respond_plan(&self, id: u64, action: &Action) {
        match self.plan_action(action) {
            Ok(plan) => {
                let commands: Vec<CommandDto> =
                    plan.steps.iter().map(|step| CommandDto::from(&step.command)).collect();
                self.emit(
                    Some(id),
                    EventBody::Plan {
                        title: plan.title,
                        warning: plan.warning,
                        commands,
                    },
                );
            }
            Err(message) => self.fail(Some(id), message),
        }
    }

    /// Re-plans a semantic action exclusively through the providers or the curl catalog.
    fn plan_action(&self, action: &Action) -> Result<PlanData, String> {
        match action {
            Action::Install {
                provider,
                pkg_kind,
                name,
            } => {
                Self::validate_name(name)?;
                let provider = self.provider_or_error(provider)?;
                let command = provider
                    .plan_install(&PackageRef::new(name.clone(), *pkg_kind))
                    .ok_or_else(|| format!("no se puede planificar la instalación de {name}"))?;
                Ok(PlanData::single(
                    format!("Instalar {name}"),
                    command,
                    Executor::Provider,
                    None,
                ))
            }
            Action::Uninstall {
                provider,
                pkg_kind,
                name,
            } => {
                Self::validate_name(name)?;
                let provider = self.provider_or_error(provider)?;
                let package = self.resolve_installed(&provider.id(), *pkg_kind, name)?;
                let command = provider.plan_uninstall(&package).ok_or_else(|| {
                    format!("no se puede planificar la desinstalación de {name}")
                })?;
                Ok(PlanData::single(
                    format!("Desinstalar {name}"),
                    command,
                    Executor::Provider,
                    None,
                ))
            }
            Action::Upgrade {
                provider,
                pkg_kind,
                name,
            } => {
                Self::validate_name(name)?;
                let provider = self.provider_or_error(provider)?;
                let provider_id = provider.id();
                let package = self.resolve_installed(&provider_id, *pkg_kind, name)?;
                let command = provider
                    .plan_upgrade(Some(&package))
                    .ok_or_else(|| Self::upgrade_plan_error(&provider_id, name))?;
                Ok(PlanData::single(
                    format!("Actualizar {name}"),
                    command,
                    Executor::Provider,
                    None,
                ))
            }
            Action::UpgradeSelected { items } => {
                if items.is_empty() {
                    return Err("No se seleccionó ningún paquete para actualizar".to_owned());
                }

                let mut seen = Vec::new();
                let mut unique = Vec::new();
                for item in items {
                    let identity = (item.provider.as_str(), item.pkg_kind, item.name.as_str());
                    if seen.contains(&identity) {
                        continue;
                    }
                    seen.push(identity);
                    unique.push(item);
                }

                let title = if unique.len() == 1 {
                    format!("Actualizar {}", unique[0].name)
                } else {
                    format!("Actualizar {} paquetes seleccionados", unique.len())
                };
                let mut steps = Vec::with_capacity(unique.len());
                for item in unique {
                    Self::validate_name(&item.name)?;
                    let provider = self.provider_or_error(&item.provider)?;
                    let provider_id = provider.id();
                    let package =
                        self.resolve_installed(&provider_id, item.pkg_kind, &item.name)?;
                    let key = package_identity(&provider_id, item.pkg_kind, &item.name);
                    let has_pending = self
                        .lock_state()
                        .upgrades
                        .iter()
                        .any(|upgrade| upgrade.id == key);
                    if !has_pending {
                        return Err(format!(
                            "{} no tiene una actualización pendiente",
                            item.name
                        ));
                    }
                    let command = provider.plan_upgrade(Some(&package)).ok_or_else(|| {
                        Self::upgrade_plan_error(&provider_id, &item.name)
                    })?;
                    steps.push(Step {
                        command,
                        executor: Executor::Provider,
                    });
                }
                Ok(PlanData {
                    title,
                    warning: Self::batch_warning(&steps),
                    steps,
                })
            }
            Action::UpgradeAll { provider } => {
                let cached = self.lock_state().upgrades.clone();
                match provider {
                    Some(raw) => {
                        let provider = self.provider_or_error(raw)?;
                        let (pending_count, steps) = Self::upgrade_steps(provider, &cached);
                        if steps.is_empty() {
                            return Err(format!(
                                "no hay actualizaciones pendientes de {}",
                                provider.display_name()
                            ));
                        }
                        let title = if pending_count > 1 {
                            format!(
                                "Actualizar {} ({} paquetes)",
                                provider.display_name(),
                                pending_count
                            )
                        } else {
                            format!("Actualizar {}", provider.display_name())
                        };
                        Ok(PlanData {
                            title,
                            warning: Self::batch_warning(&steps),
                            steps,
                        })
                    }
                    None => {
                        let mut total_packages = 0;
                        let mut steps = Vec::new();
                        for provider in &self.providers {
                            let (pending_count, provider_steps) =
                                Self::upgrade_steps(&**provider, &cached);
                            if provider_steps.is_empty() {
                                continue;
                            }
                            total_packages += pending_count;
                            steps.extend(provider_steps);
                        }
                        if steps.is_empty() {
                            return Err("no hay actualizaciones pendientes".to_owned());
                        }
                        Ok(PlanData {
                            title: format!("Actualizar todo ({total_packages} paquetes)"),
                            warning: Self::batch_warning(&steps),
                            steps,
                        })
                    }
                }
            }
            Action::CurlInstall { installer_id } => {
                let installer = self.installer_or_error(installer_id)?;
                let command = CurlCatalog::plan(&installer)
                    .ok_or_else(|| Self::CURL_REJECTED.to_owned())?;
                Ok(PlanData::single(
                    format!("Instalar {}", installer.name),
                    command,
                    Executor::Shell,
                    Some("Se descarga y ejecuta solo el instalador oficial de arriba.".to_owned()),
                ))
            }
            Action::CurlUninstall { installer_id } => {
                let installer = self.installer_or_error(installer_id)?;
                let command = CurlCatalog::plan_uninstall(&installer)
                    .ok_or_else(|| Self::CURL_REJECTED.to_owned())?;
                Ok(PlanData::single(
                    format!("Quitar {}", installer.name),
                    command,
                    Executor::Shell,
                    Some("Quita la app y el comando. Los ajustes en ~/.config se quedan.".to_owned()),
                ))
            }
        }
    }

    const CURL_REJECTED: &'static str = "ese instalador no está en la lista blanca";

    /// Plan pending upgrades, keeping the package count separate from the command count.
    fn upgrade_steps(
        provider: &dyn PackageProvider,
        upgrades: &[PackageUpgrade],
    ) -> (usize, Vec<Step>) {
        let provider_id = provider.id();
        let mut pending: Vec<&PackageUpgrade> = upgrades
            .iter()
            .filter(|upgrade| upgrade.provider == provider_id)
            .collect();
        pending.sort_by_key(|upgrade| upgrade.name.to_lowercase());
        let packages: Vec<InstalledPackage> = pending
            .into_iter()
            .map(|upgrade| {
                InstalledPackage::new(
                    upgrade.name.clone(),
                    upgrade.installed_version.clone(),
                    upgrade.provider.clone(),
                    upgrade.kind,
                )
            })
            .collect();
        let pending_count = packages.len();
        let steps = provider
            .plan_upgrade_commands(&packages)
            .into_iter()
            .map(|command| Step {
                command,
                executor: Executor::Provider,
            })
            .collect();
        (pending_count, steps)
    }

    fn upgrade_plan_error(provider_id: &ProviderId, name: &str) -> String {
        if provider_id.as_str() == "pacman" {
            "Pacman solo admite actualización completa del sistema (usa «Actualizar todo» / pacman -Syu) para evitar actualizaciones parciales".to_owned()
        } else {
            format!("no se puede planificar la actualización de {name}")
        }
    }

    fn batch_warning(steps: &[Step]) -> Option<String> {
        (steps.len() > 1).then(|| "Si un paquete falla, se continúa con el siguiente.".to_owned())
    }

    fn validate_name(name: &str) -> Result<(), String> {
        if PackageName::is_valid(name) {
            Ok(())
        } else {
            Err(format!("nombre de paquete no válido: {name}"))
        }
    }

    fn provider_or_error(&self, raw: &str) -> Result<&dyn PackageProvider, String> {
        let provider_id = ProviderId::new(raw);
        self.providers
            .iter()
            .find(|provider| provider.id() == provider_id)
            .map(|provider| &**provider)
            .ok_or_else(|| format!("gestor desconocido: {raw}"))
    }

    fn resolve_installed(
        &self,
        provider: &ProviderId,
        kind: PackageKind,
        name: &str,
    ) -> Result<InstalledPackage, String> {
        let key = package_identity(provider, kind, name);
        let state = self.lock_state();
        if let Some(package) = state.installed.iter().find(|package| package.id == key) {
            return Ok(package.clone());
        }
        // `brew outdated --json=v2` reports tap-qualified names (`owner/tap/pkg`) whereas
        // `brew list --versions` reports the short name (`pkg`). Accept known pending upgrades
        // and tap-qualified aliases of an installed Homebrew package.
        if let Some(upgrade) = state.upgrades.iter().find(|upgrade| upgrade.id == key) {
            return Ok(InstalledPackage::new(
                upgrade.name.clone(),
                upgrade.installed_version.clone(),
                upgrade.provider.clone(),
                upgrade.kind,
            ));
        }
        if provider.as_str() == ProviderId::HOMEBREW
            && let Some((_, short)) = name.rsplit_once('/')
        {
            let short_key = package_identity(provider, kind, short);
            if let Some(installed) = state.installed.iter().find(|package| package.id == short_key)
            {
                return Ok(InstalledPackage::new(
                    name.to_owned(),
                    installed.version.clone(),
                    installed.provider.clone(),
                    installed.kind,
                )
                .with_summary(installed.summary.clone())
                .with_location(installed.location.clone()));
            }
        }
        Err(format!("{name} no está en el inventario; vuelve a escanear"))
    }

    fn installer_or_error(&self, installer_id: &str) -> Result<CurlInstaller, String> {
        let cached = self
            .lock_state()
            .installers
            .iter()
            .find(|status| status.id() == installer_id)
            .map(|status| status.installer.clone());
        cached
            .or_else(|| {
                CurlCatalog::entries()
                    .into_iter()
                    .find(|entry| entry.id == installer_id)
            })
            .ok_or_else(|| Self::CURL_REJECTED.to_owned())
    }

    // --- execution --------------------------------------------------------------------

    /// Returns the `sudo` executable when `command` is an elevated `sudo -n <tool> ...` plan.
    fn sudo_binary(command: &PlannedCommand) -> Option<&str> {
        let first = command.argv.first()?;
        let second = command.argv.get(1)?;
        if command.argv.len() < 3 || second != "-n" {
            return None;
        }
        let name = Path::new(first.as_str()).file_name()?.to_str()?;
        (name == "sudo").then_some(first.as_str())
    }

    /// Builds `sudo -n -v` (check cached ticket) or `sudo -S -p "" -v` (validate password).
    fn sudo_validate_command(sudo_bin: &str, use_stdin: bool) -> PlannedCommand {
        let argv = if use_stdin {
            vec![
                sudo_bin.to_owned(),
                "-S".to_owned(),
                "-p".to_owned(),
                String::new(),
                "-v".to_owned(),
            ]
        } else {
            vec![sudo_bin.to_owned(), "-n".to_owned(), "-v".to_owned()]
        };
        let env = BTreeMap::from([
            ("LC_ALL".to_owned(), "C".to_owned()),
            ("LANG".to_owned(), "C".to_owned()),
        ]);
        PlannedCommand::new(argv, "Validar sesión de administrador (sudo)")
            .with_env(env)
            .with_working_directory(CommandDefaults::isolated_directory().map(ToOwned::to_owned))
    }

    /// Rewrites `[sudo, "-n", tool, ...]` to `[sudo, "-S", "-p", "", "--", tool, ...]` for
    /// systems where `sudoers` disables credential caching (`timestamp_timeout=0`).
    fn rewrite_sudo_stdin(command: &PlannedCommand) -> PlannedCommand {
        let mut rewritten = command.clone();
        if command.argv.len() >= 3 {
            let mut argv = Vec::with_capacity(command.argv.len() + 3);
            argv.push(command.argv[0].clone());
            argv.push("-S".to_owned());
            argv.push("-p".to_owned());
            argv.push(String::new());
            argv.push("--".to_owned());
            argv.extend_from_slice(&command.argv[2..]);
            rewritten.argv = argv;
        }
        rewritten
    }

    /// Validates `sudo` authentication before any elevated step runs.
    ///
    /// Returns `Ok(None)` when `sudo -n` can run directly using the cached ticket (avoiding
    /// ever piping the password to a child tool's stdin), or `Ok(Some(secret_line))` when the
    /// password is valid but `sudoers` does not cache credentials (`timestamp_timeout=0`).
    fn prepare_sudo(
        &self,
        sudo_bin: &str,
        sudo_password: Option<&SecretText>,
        token: &CancelToken,
    ) -> Result<Option<SecretLine>, &'static str> {
        let Some(secret) = sudo_password else {
            let check = self.provider_runner.collect_with_stdin(
                &Self::sudo_validate_command(sudo_bin, false),
                None,
                token,
            );
            if check.succeeded() {
                return Ok(None);
            }
            return Err(SUDO_AUTH_REQUIRED_ERROR);
        };
        if secret.is_empty() {
            return Err(SUDO_AUTH_FAILED_ERROR);
        }
        let line = SecretLine::from_secret(secret);
        let validated = self.provider_runner.collect_with_stdin(
            &Self::sudo_validate_command(sudo_bin, true),
            Some(line.as_bytes()),
            token,
        );
        if !validated.succeeded() {
            return Err(SUDO_AUTH_FAILED_ERROR);
        }
        // Probe whether `sudo` cached the ticket for this engine process. If so, every
        // `sudo -n <tool>` step runs with `Stdio::null()` so the password never touches a
        // child tool's stdin. Otherwise fall back to per-step `sudo -S -p "" --`.
        let cached = self.provider_runner.collect_with_stdin(
            &Self::sudo_validate_command(sudo_bin, false),
            None,
            token,
        );
        if cached.succeeded() {
            Ok(None)
        } else {
            Ok(Some(line))
        }
    }

    fn run_execute(
        &self,
        id: u64,
        action: &Action,
        expected_commands: &[String],
        dry_run: bool,
        sudo_password: Option<SecretText>,
        token: &CancelToken,
    ) {
        let plan = match self.plan_action(action) {
            Ok(plan) => plan,
            Err(message) => {
                self.fail(Some(id), message);
                return;
            }
        };
        if plan.steps.is_empty() {
            self.fail(Some(id), "el plan está vacío: no hay comandos que ejecutar");
            return;
        }
        if plan.steps.len() != expected_commands.len() {
            self.fail(
                Some(id),
                format!(
                    "el plan ha cambiado: {} comandos planificados y {} esperados; vuelve a confirmar",
                    plan.steps.len(),
                    expected_commands.len()
                ),
            );
            return;
        }
        for (step, expected) in plan.steps.iter().zip(expected_commands) {
            let planned = step.command.display();
            if &planned != expected {
                self.fail(
                    Some(id),
                    format!(
                        "el comando planificado no coincide: «{planned}» != «{expected}»; vuelve a confirmar"
                    ),
                );
                return;
            }
        }

        let per_step_sudo_secret = if dry_run {
            None
        } else if let Some(sudo_bin) = plan
            .steps
            .iter()
            .filter(|step| step.executor == Executor::Provider)
            .find_map(|step| Self::sudo_binary(&step.command))
            .map(ToOwned::to_owned)
        {
            match self.prepare_sudo(&sudo_bin, sudo_password.as_ref(), token) {
                Ok(secret) => secret,
                Err(_) if token.is_cancelled() => {
                    self.emit(
                        Some(id),
                        EventBody::OpFinished {
                            succeeded: false,
                            cancelled: true,
                            summary: format!("0/{} completados", plan.steps.len()),
                        },
                    );
                    return;
                }
                Err(message) => {
                    self.fail(Some(id), message);
                    return;
                }
            }
        } else {
            None
        };
        // Zero and release the request password immediately once pre-flight validation ends.
        drop(sudo_password);

        let total = plan.steps.len();
        let mut completed = 0_usize;
        let mut all_succeeded = true;
        let mut cancelled = false;

        for (index, step) in plan.steps.iter().enumerate() {
            if token.is_cancelled() {
                cancelled = true;
                break;
            }
            let display = step.command.display();
            self.emit(
                Some(id),
                EventBody::OpStarted {
                    index,
                    total,
                    display: display.clone(),
                    summary: step.command.summary.clone(),
                },
            );

            let mut exit_code: Option<i32> = None;
            let mut failure: Option<String> = None;
            if dry_run {
                self.emit(
                    Some(id),
                    EventBody::OpStdout {
                        text: format!("dry-run: would run {display}"),
                    },
                );
                exit_code = Some(0);
            } else {
                let sink = Arc::clone(&self.sink);
                let runner: &dyn CommandRunning = match step.executor {
                    Executor::Provider => self.provider_runner.as_ref(),
                    Executor::Shell => self.shell_runner.as_ref(),
                };
                let use_per_step_stdin = per_step_sudo_secret.is_some()
                    && step.executor == Executor::Provider
                    && Self::sudo_binary(&step.command).is_some();
                let mut forward = |event| match event {
                    OperationEvent::Started => {}
                    OperationEvent::Stdout(text) => {
                        if let Some(progress) = ProgressParser::parse(&text) {
                            (sink)(Event::new(
                                Some(id),
                                EventBody::OpProgress {
                                    progress: ProgressDto::from(&progress),
                                },
                            ));
                        }
                        (sink)(Event::new(Some(id), EventBody::OpStdout { text }));
                    }
                    OperationEvent::Stderr(text) => {
                        if let Some(progress) = ProgressParser::parse(&text) {
                            (sink)(Event::new(
                                Some(id),
                                EventBody::OpProgress {
                                    progress: ProgressDto::from(&progress),
                                },
                            ));
                        }
                        let is_error = !ProgressParser::is_non_error_stderr(&text);
                        (sink)(Event::new(
                            Some(id),
                            EventBody::OpStderr { text, is_error },
                        ));
                    }
                    OperationEvent::Finished(code) => exit_code = Some(code),
                    OperationEvent::Failed(message) => failure = Some(message),
                };
                if use_per_step_stdin {
                    let rewritten = Self::rewrite_sudo_stdin(&step.command);
                    let stdin_bytes = per_step_sudo_secret.as_ref().map(SecretLine::as_bytes);
                    runner.run_streaming_with_stdin(&rewritten, stdin_bytes, token, &mut forward);
                } else {
                    runner.run_streaming(&step.command, token, &mut forward);
                }
            }

            let succeeded = failure.is_none() && exit_code == Some(0);
            if succeeded {
                completed += 1;
            } else {
                all_succeeded = false;
            }
            self.emit(
                Some(id),
                EventBody::OpStepDone {
                    index,
                    exit_code: exit_code.unwrap_or(-1),
                    succeeded,
                    failure,
                },
            );
            if token.is_cancelled() {
                cancelled = true;
                break;
            }
        }

        self.emit(
            Some(id),
            EventBody::OpFinished {
                succeeded: all_succeeded && !cancelled,
                cancelled,
                summary: format!("{completed}/{total} completados"),
            },
        );
    }

    // --- details and search -----------------------------------------------------------

    fn respond_details(&self, id: u64, provider: &str, kind: PackageKind, name: &str) {
        let provider = match self.provider_or_error(provider) {
            Ok(provider) => provider,
            Err(message) => {
                self.fail(Some(id), message);
                return;
            }
        };
        let provider_id = provider.id();
        let package = self
            .lock_state()
            .installed
            .iter()
            .find(|package| package.id == package_identity(&provider_id, kind, name))
            .cloned()
            .unwrap_or_else(|| InstalledPackage::new(name.to_owned(), String::new(), provider_id, kind));
        match provider.details(&package) {
            Ok(details) => self.emit(
                Some(id),
                EventBody::Details {
                    package_id: package.id,
                    details: DetailsDto::from(&details),
                },
            ),
            Err(failure) => self.fail(Some(id), failure.message),
        }
    }

    fn respond_search(&self, id: u64, provider: &str, query: &str) {
        let provider = match self.provider_or_error(provider) {
            Ok(provider) => provider,
            Err(message) => {
                self.fail(Some(id), message);
                return;
            }
        };
        match provider.search(query) {
            Ok(items) => {
                let items: Vec<RemotePackageDto> = items.iter().map(RemotePackageDto::from).collect();
                self.emit(
                    Some(id),
                    EventBody::SearchResults {
                        provider: provider.id().to_string(),
                        query: query.to_owned(),
                        items,
                    },
                );
            }
            Err(failure) => self.fail(Some(id), failure.message),
        }
    }
}
