//! Deterministic tests for the NDJSON engine: streaming order, server-side re-planning,
//! guarded execution, cancellation and progress parsing.
//!
//! Providers are mocked where the test cares about ordering, and the real `HomebrewProvider` is
//! driven through `StaticLocator` + `ScriptedRunner` in the integration test at the bottom.

use curlbrew_core::{
    CancelToken, CommandRunning, InstalledPackage, OperationEvent, PackageDetails, PackageKind,
    PackageName, PackageProvider, PackageRef, PackageUpgrade, PlannedCommand, ProviderAvailability,
    ProviderFailure, ProviderId, RemotePackage, ScriptedRunner, Script, StaticLocator,
};
use curlbrew_engine::protocol::{
    Action, CommandDto, Event, EventBody, InstallerDto, ProgressDto, ProviderSnapshotDto, Request,
    SecretText, SelectedPackageDto, UpgradeDto,
};
use curlbrew_engine::server::{
    EngineServer, EventSink, InstallerSource, SUDO_AUTH_FAILED_ERROR, SUDO_AUTH_REQUIRED_ERROR,
};
use curlbrew_providers::{
    AllowlistedShellRunner, CurlCatalog, CurlInstallerStatus, CurlPresence, HomebrewProvider,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// --- fixtures --------------------------------------------------------------------------

/// Provider double: fixed availability, inventory and upgrades; commands are planned locally.
struct MockProvider {
    id: ProviderId,
    name: &'static str,
    availability: ProviderAvailability,
    installed: Vec<InstalledPackage>,
    load_error: Option<String>,
    upgrades: Vec<PackageUpgrade>,
    transactional: bool,
}

impl MockProvider {
    fn binary(&self) -> String {
        format!("/mock/{}", self.id)
    }
}

impl PackageProvider for MockProvider {
    fn id(&self) -> ProviderId {
        self.id.clone()
    }

    fn display_name(&self) -> &str {
        self.name
    }

    fn availability(&self) -> ProviderAvailability {
        self.availability.clone()
    }

    fn installed(&self) -> Result<Vec<InstalledPackage>, ProviderFailure> {
        match &self.load_error {
            Some(message) => Err(ProviderFailure::new(self.id.clone(), message.clone())),
            None => Ok(self.installed.clone()),
        }
    }

    fn search(&self, query: &str) -> Result<Vec<RemotePackage>, ProviderFailure> {
        Ok(vec![RemotePackage::new(
            format!("{query}-tool"),
            "1.0.0",
            format!("Resultado simulado de {}", self.name),
            self.id.clone(),
            PackageKind::GlobalPackage,
        )])
    }

    fn details(&self, package: &InstalledPackage) -> Result<PackageDetails, ProviderFailure> {
        Ok(PackageDetails {
            summary: format!("Detalles de {}", package.name),
            homepage: Some("https://example.test".to_owned()),
            location: package.location.clone(),
            dependencies: vec!["oniguruma".to_owned()],
            pinned: false,
        })
    }

    fn upgrades(&self) -> Result<Vec<PackageUpgrade>, ProviderFailure> {
        Ok(self.upgrades.clone())
    }

    fn plan_install(&self, package: &PackageRef) -> Option<PlannedCommand> {
        Some(PlannedCommand::new(
            vec![self.binary(), "install".to_owned(), package.name.clone()],
            format!("Instalar {} con {}", package.name, self.name),
        ))
    }

    fn plan_uninstall(&self, package: &InstalledPackage) -> Option<PlannedCommand> {
        Some(PlannedCommand::new(
            vec![self.binary(), "uninstall".to_owned(), package.name.clone()],
            format!("Desinstalar {} con {}", package.name, self.name),
        ))
    }

    fn plan_upgrade(&self, package: Option<&InstalledPackage>) -> Option<PlannedCommand> {
        if self.transactional {
            return None;
        }
        let package = package?;
        Some(PlannedCommand::new(
            vec![self.binary(), "upgrade".to_owned(), package.name.clone()],
            format!("Actualizar {} con {}", package.name, self.name),
        ))
    }

    fn plan_upgrade_commands(&self, packages: &[InstalledPackage]) -> Vec<PlannedCommand> {
        if self.transactional {
            if packages.is_empty() {
                return Vec::new();
            }
            return vec![PlannedCommand::new(
                pacman_argv(),
                "Actualizar todo el sistema con Pacman",
            )];
        }
        let mut sorted: Vec<&InstalledPackage> = packages.iter().collect();
        sorted.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.name.cmp(&b.name))
        });
        sorted
            .into_iter()
            .filter_map(|package| self.plan_upgrade(Some(package)))
            .collect()
    }
}

fn pacman_argv() -> Vec<String> {
    ["sudo", "-n", "pacman", "-Syu", "--noconfirm"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

const PACMAN_UPGRADE_DISPLAY: &str = "sudo -n pacman -Syu --noconfirm";
const PACMAN_UPGRADE_ERROR: &str = "Pacman solo admite actualización completa del sistema (usa «Actualizar todo» / pacman -Syu) para evitar actualizaciones parciales";

fn demo_providers() -> Vec<Box<dyn PackageProvider>> {
    let jq = InstalledPackage::new("jq", "1.7.1", ProviderId::homebrew(), PackageKind::Formula)
        .with_summary("Procesador JSON");
    let ripgrep =
        InstalledPackage::new("ripgrep", "14.1.0", ProviderId::homebrew(), PackageKind::Formula);
    let typescript = InstalledPackage::new(
        "typescript",
        "5.6.2",
        ProviderId::npm(),
        PackageKind::GlobalPackage,
    );
    vec![
        Box::new(MockProvider {
            id: ProviderId::homebrew(),
            name: "Homebrew",
            availability: ProviderAvailability::Available {
                version: "Homebrew 4.4.0".to_owned(),
                binary: "/mock/homebrew".to_owned(),
            },
            installed: vec![jq, ripgrep],
            load_error: None,
            transactional: false,
            upgrades: vec![PackageUpgrade::new(
                "jq",
                ProviderId::homebrew(),
                PackageKind::Formula,
                "1.7.1",
                "1.8.0",
                false,
            )],
        }),
        Box::new(MockProvider {
            id: ProviderId::npm(),
            name: "npm",
            availability: ProviderAvailability::Available {
                version: "10.8.1".to_owned(),
                binary: "/mock/npm".to_owned(),
            },
            installed: vec![typescript],
            load_error: None,
            transactional: false,
            upgrades: vec![PackageUpgrade::new(
                "typescript",
                ProviderId::npm(),
                PackageKind::GlobalPackage,
                "5.6.2",
                "5.7.2",
                false,
            )],
        }),
        Box::new(MockProvider {
            id: ProviderId::pnpm(),
            name: "pnpm",
            availability: ProviderAvailability::Missing {
                expected_binary: "pnpm".to_owned(),
            },
            installed: Vec::new(),
            load_error: Some("pnpm no está instalado".to_owned()),
            transactional: false,
            upgrades: Vec::new(),
        }),
        Box::new(MockProvider {
            id: ProviderId::bun(),
            name: "bun",
            availability: ProviderAvailability::Available {
                version: "1.1.30".to_owned(),
                binary: "/mock/bun".to_owned(),
            },
            installed: Vec::new(),
            load_error: None,
            transactional: false,
            upgrades: Vec::new(),
        }),
    ]
}

fn provider_with_upgrades(
    id: &str,
    name: &'static str,
    names: &[&str],
    transactional: bool,
) -> MockProvider {
    let provider_id = ProviderId::new(id);
    let installed = names
        .iter()
        .map(|name| {
            InstalledPackage::new(
                *name,
                "1.0.0",
                provider_id.clone(),
                PackageKind::GlobalPackage,
            )
        })
        .collect();
    let upgrades = names
        .iter()
        .map(|name| {
            PackageUpgrade::new(
                *name,
                provider_id.clone(),
                PackageKind::GlobalPackage,
                "1.0.0",
                "1.1.0",
                false,
            )
        })
        .collect();
    MockProvider {
        id: provider_id,
        name,
        availability: ProviderAvailability::Available {
            version: format!("{name} 1.0.0"),
            binary: format!("/mock/{id}"),
        },
        installed,
        load_error: None,
        upgrades,
        transactional,
    }
}

fn demo_installers() -> Vec<CurlInstallerStatus> {
    let entries = CurlCatalog::entries();
    let find = |id: &str| {
        entries
            .iter()
            .find(|entry| entry.id == id)
            .unwrap_or_else(|| panic!("{id} debe existir en el catálogo"))
            .clone()
    };
    vec![
        CurlInstallerStatus {
            installer: find("magpie"),
            presence: CurlPresence::Installed {
                path: "/Applications/magpie.app/Contents/MacOS/magpie".to_owned(),
                version: Some("0.9.1".to_owned()),
            },
        },
        CurlInstallerStatus {
            installer: find("nvm"),
            presence: CurlPresence::Missing,
        },
    ]
}

/// `Arc<ScriptedRunner>` is not `CommandRunning`, so share it through a local newtype.
#[derive(Clone)]
struct SharedRunner(Arc<ScriptedRunner>);

impl CommandRunning for SharedRunner {
    fn run_streaming(
        &self,
        command: &PlannedCommand,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(OperationEvent),
    ) {
        self.0.run_streaming(command, cancel, on_event);
    }

    fn run_streaming_with_stdin(
        &self,
        command: &PlannedCommand,
        stdin: Option<&[u8]>,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(OperationEvent),
    ) {
        self.0
            .run_streaming_with_stdin(command, stdin, cancel, on_event);
    }
}

/// Runner that blocks until the cancel token fires, to exercise cancellation end to end.
struct BlockingRunner;

impl CommandRunning for BlockingRunner {
    fn run_streaming(
        &self,
        _command: &PlannedCommand,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(OperationEvent),
    ) {
        on_event(OperationEvent::Started);
        while !cancel.is_cancelled() {
            std::thread::sleep(Duration::from_millis(5));
        }
        on_event(OperationEvent::Failed("cancelado".to_owned()));
    }
}

// --- harness ---------------------------------------------------------------------------

struct Harness {
    server: Arc<EngineServer>,
    events: Arc<Mutex<Vec<Event>>>,
}

impl Harness {
    fn new(
        providers: Vec<Box<dyn PackageProvider>>,
        provider_runner: Arc<dyn CommandRunning>,
        shell_runner: Arc<dyn CommandRunning>,
    ) -> Self {
        let events = Arc::new(Mutex::new(Vec::new()));
        let collected = Arc::clone(&events);
        let sink: EventSink = Arc::new(move |event: Event| {
            collected
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(event);
        });
        let source: InstallerSource = Box::new(demo_installers);
        let server = Arc::new(EngineServer::new(
            providers,
            source,
            provider_runner,
            shell_runner,
            sink,
        ));
        Self { server, events }
    }

    fn scripted() -> (Self, Arc<ScriptedRunner>) {
        Self::scripted_with(demo_providers())
    }

    fn scripted_with(providers: Vec<Box<dyn PackageProvider>>) -> (Self, Arc<ScriptedRunner>) {
        let runner = Arc::new(ScriptedRunner::new());
        let shared = SharedRunner(Arc::clone(&runner));
        let provider_runner: Arc<dyn CommandRunning> = Arc::new(shared.clone());
        let shell_runner: Arc<dyn CommandRunning> =
            Arc::new(AllowlistedShellRunner::new(CurlCatalog::commands(), shared));
        (Self::new(providers, provider_runner, shell_runner), runner)
    }

    fn snapshot(&self) -> Vec<Event> {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn clear(&self) {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    fn wait_for<F>(&self, predicate: F, what: &str) -> Vec<Event>
    where
        F: Fn(&[Event]) -> bool,
    {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let events = self.snapshot();
            if predicate(&events) {
                return events;
            }
            assert!(
                Instant::now() < deadline,
                "tiempo agotado esperando {what}; eventos: {events:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn scan(&self) -> Vec<Event> {
        self.clear();
        self.server.handle(Request::Scan { id: 2 });
        self.wait_for(
            |events| {
                events
                    .iter()
                    .any(|event| matches!(event.body, EventBody::ScanDone { .. }))
            },
            "scan_done",
        )
    }

    fn plan(&self, id: u64, action: Action) -> Vec<Event> {
        self.clear();
        self.server.handle(Request::Plan { id, action });
        self.snapshot()
    }

    fn execute(
        &self,
        id: u64,
        action: Action,
        expected_commands: Vec<String>,
        dry_run: bool,
    ) -> Vec<Event> {
        self.execute_with_password(id, action, expected_commands, dry_run, None)
    }

    fn execute_with_password(
        &self,
        id: u64,
        action: Action,
        expected_commands: Vec<String>,
        dry_run: bool,
        sudo_password: Option<SecretText>,
    ) -> Vec<Event> {
        self.clear();
        let request = match sudo_password {
            Some(sudo_password) => Request::ExecuteSudo {
                id,
                action,
                expected_commands,
                dry_run,
                sudo_password,
            },
            None => Request::Execute {
                id,
                action,
                expected_commands,
                dry_run,
            },
        };
        self.server.handle(request);
        self.wait_for(
            |events| {
                events.iter().any(|event| {
                    matches!(
                        event.body,
                        EventBody::OpFinished { .. } | EventBody::Error { .. }
                    )
                })
            },
            "fin de la ejecución",
        )
    }
}

// --- event helpers ---------------------------------------------------------------------

fn tag(event: &Event) -> &'static str {
    match &event.body {
        EventBody::Hello { .. } => "hello",
        EventBody::ScanProgress { .. } => "scan_progress",
        EventBody::ProviderSnapshot { .. } => "provider_snapshot",
        EventBody::Packages { .. } => "packages",
        EventBody::Installers { .. } => "installers",
        EventBody::Upgrades { .. } => "upgrades",
        EventBody::ScanDone { .. } => "scan_done",
        EventBody::Details { .. } => "details",
        EventBody::SearchResults { .. } => "search_results",
        EventBody::Plan { .. } => "plan",
        EventBody::OpStarted { .. } => "op_started",
        EventBody::OpStdout { .. } => "op_stdout",
        EventBody::OpStderr { .. } => "op_stderr",
        EventBody::OpProgress { .. } => "op_progress",
        EventBody::OpStepDone { .. } => "op_step_done",
        EventBody::OpFinished { .. } => "op_finished",
        EventBody::Error { .. } => "error",
    }
}

fn tags(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(tag).collect()
}

fn plan_body(events: &[Event]) -> (String, Option<String>, Vec<CommandDto>) {
    events
        .iter()
        .find_map(|event| match &event.body {
            EventBody::Plan {
                title,
                warning,
                commands,
            } => Some((title.clone(), warning.clone(), commands.clone())),
            _ => None,
        })
        .expect("se esperaba un evento plan")
}

fn error_message(events: &[Event]) -> String {
    events
        .iter()
        .find_map(|event| match &event.body {
            EventBody::Error { message } => Some(message.clone()),
            _ => None,
        })
        .expect("se esperaba un evento error")
}

fn snapshots(events: &[Event]) -> Vec<ProviderSnapshotDto> {
    events
        .iter()
        .filter_map(|event| match &event.body {
            EventBody::ProviderSnapshot { snapshot } => Some(snapshot.clone()),
            _ => None,
        })
        .collect()
}

fn installers(events: &[Event]) -> Vec<InstallerDto> {
    events
        .iter()
        .find_map(|event| match &event.body {
            EventBody::Installers { items } => Some(items.clone()),
            _ => None,
        })
        .expect("se esperaba un evento installers")
}

fn upgrades(events: &[Event]) -> Vec<UpgradeDto> {
    events
        .iter()
        .find_map(|event| match &event.body {
            EventBody::Upgrades { items } => Some(items.clone()),
            _ => None,
        })
        .expect("se esperaba un evento upgrades")
}

fn op_progress(events: &[Event]) -> Vec<ProgressDto> {
    events
        .iter()
        .filter_map(|event| match &event.body {
            EventBody::OpProgress { progress } => Some(progress.clone()),
            _ => None,
        })
        .collect()
}

fn op_stderr(events: &[Event]) -> Vec<(String, bool)> {
    events
        .iter()
        .filter_map(|event| match &event.body {
            EventBody::OpStderr { text, is_error } => Some((text.clone(), *is_error)),
            _ => None,
        })
        .collect()
}

fn step_outcome(events: &[Event]) -> (i32, bool, Option<String>) {
    events
        .iter()
        .find_map(|event| match &event.body {
            EventBody::OpStepDone {
                exit_code,
                succeeded,
                failure,
                ..
            } => Some((*exit_code, *succeeded, failure.clone())),
            _ => None,
        })
        .expect("se esperaba un evento op_step_done")
}

fn finished(events: &[Event]) -> (bool, bool, String) {
    events
        .iter()
        .find_map(|event| match &event.body {
            EventBody::OpFinished {
                succeeded,
                cancelled,
                summary,
            } => Some((*succeeded, *cancelled, summary.clone())),
            _ => None,
        })
        .expect("se esperaba un evento op_finished")
}

// --- action builders -------------------------------------------------------------------

fn install_action(provider: &str, kind: PackageKind, name: &str) -> Action {
    Action::Install {
        provider: provider.to_owned(),
        pkg_kind: kind,
        name: name.to_owned(),
    }
}

fn uninstall_action(provider: &str, kind: PackageKind, name: &str) -> Action {
    Action::Uninstall {
        provider: provider.to_owned(),
        pkg_kind: kind,
        name: name.to_owned(),
    }
}

fn upgrade_action(provider: &str, kind: PackageKind, name: &str) -> Action {
    Action::Upgrade {
        provider: provider.to_owned(),
        pkg_kind: kind,
        name: name.to_owned(),
    }
}

fn upgrade_selected_action(items: &[(&str, PackageKind, &str)]) -> Action {
    Action::UpgradeSelected {
        items: items
            .iter()
            .map(|(provider, pkg_kind, name)| SelectedPackageDto {
                provider: (*provider).to_owned(),
                pkg_kind: *pkg_kind,
                name: (*name).to_owned(),
            })
            .collect(),
    }
}

// --- tests -----------------------------------------------------------------------------

#[test]
fn hello_reports_version_and_provider_order() {
    let (harness, _) = Harness::scripted();
    harness.server.handle(Request::Hello { id: 1 });

    let events = harness.snapshot();
    assert_eq!(tags(&events), vec!["hello"]);
    assert_eq!(events[0].id, Some(1));
    match &events[0].body {
        EventBody::Hello { version, providers } => {
            assert_eq!(version, env!("CARGO_PKG_VERSION"));
            assert_eq!(
                providers,
                &vec![
                    "homebrew".to_owned(),
                    "npm".to_owned(),
                    "pnpm".to_owned(),
                    "bun".to_owned()
                ]
            );
        }
        other => panic!("se esperaba hello, llegó {other:?}"),
    }
}

#[test]
fn scan_streams_in_provider_catalog_order() {
    let (harness, _) = Harness::scripted();
    let events = harness.scan();

    assert_eq!(
        tags(&events),
        vec![
            "scan_progress",
            "provider_snapshot",
            "packages",
            "scan_progress",
            "provider_snapshot",
            "packages",
            "scan_progress",
            "provider_snapshot",
            "packages",
            "scan_progress",
            "provider_snapshot",
            "packages",
            "scan_progress",
            "installers",
            "scan_progress",
            "scan_progress",
            "scan_progress",
            "upgrades",
            "scan_done",
        ]
    );

    let snapshots = snapshots(&events);
    let ids: Vec<&str> = snapshots.iter().map(|snapshot| snapshot.id.as_str()).collect();
    assert_eq!(ids, vec!["homebrew", "npm", "pnpm", "bun"]);
    assert_eq!(snapshots[0].status, "available");
    assert_eq!(snapshots[0].version.as_deref(), Some("Homebrew 4.4.0"));
    assert_eq!(snapshots[0].binary.as_deref(), Some("/mock/homebrew"));
    assert_eq!(snapshots[0].package_count, 2);
    assert_eq!(snapshots[0].load_error, None);
    assert_eq!(snapshots[2].status, "missing");
    assert_eq!(snapshots[2].expected_binary.as_deref(), Some("pnpm"));
    assert_eq!(snapshots[2].package_count, 0);
    assert_eq!(
        snapshots[2].load_error.as_deref(),
        Some("pnpm no está instalado")
    );

    let package_providers: Vec<String> = events
        .iter()
        .filter_map(|event| match &event.body {
            EventBody::Packages { provider, .. } => Some(provider.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(package_providers, vec!["homebrew", "npm", "pnpm", "bun"]);
    let first_packages = events
        .iter()
        .find_map(|event| match &event.body {
            EventBody::Packages { items, .. } => Some(items.clone()),
            _ => None,
        })
        .expect("paquetes de Homebrew");
    let names: Vec<&str> = first_packages.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, vec!["jq", "ripgrep"]);
    assert_eq!(first_packages[0].kind, PackageKind::Formula);

    let installers = installers(&events);
    assert_eq!(installers.len(), 2);
    assert_eq!(installers[0].id, "magpie");
    assert!(installers[0].installed);
    assert_eq!(
        installers[0].path.as_deref(),
        Some("/Applications/magpie.app/Contents/MacOS/magpie")
    );
    assert_eq!(installers[1].id, "nvm");
    assert!(!installers[1].installed);

    let upgrades = upgrades(&events);
    let upgrade_names: Vec<&str> = upgrades.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(upgrade_names, vec!["jq", "typescript"]);
    assert_eq!(upgrades[1].available_version, "5.7.2");
}

#[test]
fn plan_covers_every_action_kind() {
    let (harness, _) = Harness::scripted();
    harness.scan();

    let events = harness.plan(
        11,
        upgrade_action("homebrew", PackageKind::Formula, "jq"),
    );
    assert_eq!(tags(&events), vec!["plan"]);
    let (title, warning, commands) = plan_body(&events);
    assert_eq!(title, "Actualizar jq");
    assert_eq!(warning, None);
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].display, "/mock/homebrew upgrade jq");
    assert_eq!(
        commands[0].argv,
        vec!["/mock/homebrew".to_owned(), "upgrade".to_owned(), "jq".to_owned()]
    );

    let events = harness.plan(
        12,
        uninstall_action("homebrew", PackageKind::Formula, "jq"),
    );
    let (title, _, commands) = plan_body(&events);
    assert_eq!(title, "Desinstalar jq");
    assert_eq!(commands[0].display, "/mock/homebrew uninstall jq");

    let events = harness.plan(13, install_action("homebrew", PackageKind::Formula, "fd"));
    let (title, _, commands) = plan_body(&events);
    assert_eq!(title, "Instalar fd");
    assert_eq!(commands[0].display, "/mock/homebrew install fd");

    let events = harness.plan(
        14,
        Action::UpgradeAll {
            provider: Some("homebrew".to_owned()),
        },
    );
    let (title, warning, commands) = plan_body(&events);
    assert_eq!(title, "Actualizar Homebrew");
    assert_eq!(warning, None);
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].display, "/mock/homebrew upgrade jq");

    let events = harness.plan(15, Action::UpgradeAll { provider: None });
    let (title, warning, commands) = plan_body(&events);
    assert_eq!(title, "Actualizar todo (2 paquetes)");
    assert_eq!(
        warning.as_deref(),
        Some("Si un paquete falla, se continúa con el siguiente.")
    );
    let displays: Vec<&str> = commands.iter().map(|command| command.display.as_str()).collect();
    assert_eq!(
        displays,
        vec!["/mock/homebrew upgrade jq", "/mock/npm upgrade typescript"]
    );

    let magpie = CurlCatalog::entries()
        .into_iter()
        .find(|entry| entry.id == "magpie")
        .expect("magpie en el catálogo");

    let events = harness.plan(
        16,
        Action::CurlInstall {
            installer_id: "magpie".to_owned(),
        },
    );
    let (title, warning, commands) = plan_body(&events);
    assert_eq!(title, "Instalar Magpie");
    assert!(warning.is_some());
    let install = CurlCatalog::plan(&magpie).expect("plan del instalador");
    assert_eq!(commands[0].display, install.display());
    assert_eq!(commands[0].argv[0], install.argv[0]);
    assert_eq!(commands[0].argv[1], "-lc");
    assert_eq!(commands[0].argv[2], magpie.command);

    let events = harness.plan(
        17,
        Action::CurlUninstall {
            installer_id: "magpie".to_owned(),
        },
    );
    let (title, _, commands) = plan_body(&events);
    assert_eq!(title, "Quitar Magpie");
    let uninstall = CurlCatalog::plan_uninstall(&magpie).expect("plan de desinstalación");
    assert_eq!(commands[0].display, uninstall.display());
}

#[test]
fn upgrade_all_executes_one_transaction_for_multiple_pacman_packages() {
    let (harness, runner) = Harness::scripted_with(vec![Box::new(provider_with_upgrades(
        "pacman",
        "Pacman",
        &["alpha", "beta", "gamma"],
        true,
    ))]);
    harness.scan();

    let action = Action::UpgradeAll {
        provider: Some("pacman".to_owned()),
    };
    let events = harness.plan(80, action.clone());
    assert_eq!(tags(&events), vec!["plan"]);
    let (title, warning, commands) = plan_body(&events);
    assert_eq!(title, "Actualizar Pacman (3 paquetes)");
    assert_eq!(warning, None);
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].argv, pacman_argv());
    assert_eq!(commands[0].display, PACMAN_UPGRADE_DISPLAY);

    runner.set(&["sudo", "-n", "-v"], Script::ok(""));
    runner.set(&pacman_argv(), Script::ok(""));
    let events = harness.execute(
        81,
        action,
        vec![PACMAN_UPGRADE_DISPLAY.to_owned()],
        false,
    );
    let (succeeded, cancelled, summary) = finished(&events);
    assert!(succeeded);
    assert!(!cancelled);
    assert_eq!(summary, "1/1 completados");
    assert_eq!(
        runner.ran(),
        vec![
            vec!["sudo".to_owned(), "-n".to_owned(), "-v".to_owned()],
            pacman_argv()
        ]
    );
}

#[test]
fn upgrade_all_without_provider_counts_packages_in_one_transaction() {
    let (harness, _) = Harness::scripted_with(vec![Box::new(provider_with_upgrades(
        "pacman",
        "Pacman",
        &["alpha", "beta", "gamma"],
        true,
    ))]);
    harness.scan();

    let events = harness.plan(82, Action::UpgradeAll { provider: None });
    assert_eq!(tags(&events), vec!["plan"]);
    let (title, warning, commands) = plan_body(&events);
    assert_eq!(title, "Actualizar todo (3 paquetes)");
    assert_eq!(warning, None);
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].display, PACMAN_UPGRADE_DISPLAY);
}

#[test]
fn upgrade_all_combines_per_package_and_transactional_steps_in_order() {
    let (harness, runner) = Harness::scripted_with(vec![
        Box::new(provider_with_upgrades("homebrew", "Homebrew", &["jq"], false)),
        Box::new(provider_with_upgrades(
            "pacman",
            "Pacman",
            &["alpha", "beta", "gamma"],
            true,
        )),
    ]);
    harness.scan();

    let action = Action::UpgradeAll { provider: None };
    let events = harness.plan(90, action.clone());
    assert_eq!(tags(&events), vec!["plan"]);
    let (title, warning, commands) = plan_body(&events);
    assert_eq!(title, "Actualizar todo (4 paquetes)");
    assert_eq!(
        warning.as_deref(),
        Some("Si un paquete falla, se continúa con el siguiente.")
    );
    let displays: Vec<&str> = commands
        .iter()
        .map(|command| command.display.as_str())
        .collect();
    assert_eq!(
        displays,
        vec!["/mock/homebrew upgrade jq", PACMAN_UPGRADE_DISPLAY]
    );

    runner.set(&["sudo", "-n", "-v"], Script::ok(""));
    runner.set(&["/mock/homebrew", "upgrade", "jq"], Script::ok(""));
    runner.set(&pacman_argv(), Script::ok(""));
    let expected: Vec<String> = commands
        .iter()
        .map(|command| command.display.clone())
        .collect();
    let events = harness.execute(91, action, expected, false);
    let (succeeded, cancelled, summary) = finished(&events);
    assert!(succeeded);
    assert!(!cancelled);
    assert_eq!(summary, "2/2 completados");
    assert_eq!(
        runner.ran(),
        vec![
            vec!["sudo".to_owned(), "-n".to_owned(), "-v".to_owned()],
            vec![
                "/mock/homebrew".to_owned(),
                "upgrade".to_owned(),
                "jq".to_owned(),
            ],
            pacman_argv(),
        ]
    );
}

#[test]
fn pacman_rejects_individual_and_selected_upgrades_without_spawning() {
    let (harness, runner) = Harness::scripted_with(vec![Box::new(provider_with_upgrades(
        "pacman",
        "Pacman",
        &["alpha", "beta", "gamma"],
        true,
    ))]);
    harness.scan();

    let actions = [
        upgrade_action("pacman", PackageKind::GlobalPackage, "alpha"),
        upgrade_selected_action(&[("pacman", PackageKind::GlobalPackage, "alpha")]),
    ];
    for (index, action) in actions.into_iter().enumerate() {
        let id = 100 + index as u64;
        let events = harness.plan(id, action.clone());
        assert_eq!(tags(&events), vec!["error"]);
        assert_eq!(error_message(&events), PACMAN_UPGRADE_ERROR);

        let events = harness.execute(
            id + 10,
            action,
            vec![PACMAN_UPGRADE_DISPLAY.to_owned()],
            false,
        );
        assert_eq!(tags(&events), vec!["error"]);
        assert_eq!(error_message(&events), PACMAN_UPGRADE_ERROR);
    }
    assert!(runner.ran().is_empty(), "no se debe lanzar ningún proceso");
}

#[test]
fn upgrade_selected_plans_and_executes_across_providers() {
    let (harness, runner) = Harness::scripted();
    runner.set(&["/mock/homebrew", "upgrade", "jq"], Script::ok(""));
    runner.set(&["/mock/npm", "upgrade", "typescript"], Script::ok(""));
    harness.scan();

    let action = upgrade_selected_action(&[
        ("homebrew", PackageKind::Formula, "jq"),
        ("npm", PackageKind::GlobalPackage, "typescript"),
    ]);
    let events = harness.plan(18, action.clone());
    assert_eq!(tags(&events), vec!["plan"]);
    let (title, warning, commands) = plan_body(&events);
    assert_eq!(title, "Actualizar 2 paquetes seleccionados");
    assert_eq!(
        warning.as_deref(),
        Some("Si un paquete falla, se continúa con el siguiente.")
    );
    let expected: Vec<String> = commands
        .iter()
        .map(|command| command.display.clone())
        .collect();
    assert_eq!(
        expected,
        vec![
            "/mock/homebrew upgrade jq".to_owned(),
            "/mock/npm upgrade typescript".to_owned(),
        ]
    );

    let events = harness.execute(19, action, expected, false);
    let (succeeded, cancelled, summary) = finished(&events);
    assert!(succeeded);
    assert!(!cancelled);
    assert_eq!(summary, "2/2 completados");
    assert_eq!(
        runner.ran(),
        vec![
            vec![
                "/mock/homebrew".to_owned(),
                "upgrade".to_owned(),
                "jq".to_owned(),
            ],
            vec![
                "/mock/npm".to_owned(),
                "upgrade".to_owned(),
                "typescript".to_owned(),
            ],
        ]
    );
}

#[test]
fn upgrade_selected_deduplicates_preserving_first_occurrence() {
    let (harness, _) = Harness::scripted();
    harness.scan();

    let events = harness.plan(
        20,
        upgrade_selected_action(&[
            ("npm", PackageKind::GlobalPackage, "typescript"),
            ("homebrew", PackageKind::Formula, "jq"),
            ("npm", PackageKind::GlobalPackage, "typescript"),
            ("homebrew", PackageKind::Formula, "jq"),
        ]),
    );
    let (title, _, commands) = plan_body(&events);
    assert_eq!(title, "Actualizar 2 paquetes seleccionados");
    let displays: Vec<&str> = commands
        .iter()
        .map(|command| command.display.as_str())
        .collect();
    assert_eq!(
        displays,
        vec!["/mock/npm upgrade typescript", "/mock/homebrew upgrade jq"]
    );
}

#[test]
fn upgrade_selected_rejects_empty_invalid_missing_and_not_pending() {
    let (harness, runner) = Harness::scripted();
    harness.scan();

    let cases = [
        (
            upgrade_selected_action(&[]),
            "No se seleccionó ningún paquete para actualizar",
        ),
        (
            upgrade_selected_action(&[("homebrew", PackageKind::Formula, "--force")]),
            "nombre de paquete no válido",
        ),
        (
            upgrade_selected_action(&[("homebrew", PackageKind::Formula, "missing")]),
            "no está en el inventario",
        ),
        (
            upgrade_selected_action(&[("homebrew", PackageKind::Formula, "ripgrep")]),
            "no tiene una actualización pendiente",
        ),
    ];
    for (index, (action, expected)) in cases.into_iter().enumerate() {
        let events = harness.plan(30 + index as u64, action);
        assert_eq!(tags(&events), vec!["error"]);
        assert!(
            error_message(&events).contains(expected),
            "error inesperado: {}",
            error_message(&events)
        );
    }
    assert!(runner.ran().is_empty());
}

#[test]
fn upgrade_selected_execute_rejects_mismatched_or_empty_expected_commands() {
    let (harness, runner) = Harness::scripted();
    harness.scan();
    let action = upgrade_selected_action(&[("homebrew", PackageKind::Formula, "jq")]);

    let events = harness.execute(
        40,
        action.clone(),
        vec!["/mock/homebrew upgrade jqX".to_owned()],
        false,
    );
    assert_eq!(tags(&events), vec!["error"]);
    assert!(error_message(&events).contains("no coincide"));
    assert!(runner.ran().is_empty());

    let events = harness.execute(41, action, Vec::new(), false);
    assert_eq!(tags(&events), vec!["error"]);
    assert!(error_message(&events).contains("el plan ha cambiado"));
    assert!(runner.ran().is_empty(), "no se debe lanzar ningún proceso");
}

#[test]
fn execute_rejects_mismatched_or_empty_expected_commands() {
    let (harness, runner) = Harness::scripted();
    harness.scan();

    let events = harness.execute(
        21,
        upgrade_action("homebrew", PackageKind::Formula, "jq"),
        vec!["/mock/homebrew upgrade jqX".to_owned()],
        false,
    );
    assert_eq!(tags(&events), vec!["error"]);
    assert!(error_message(&events).contains("no coincide"));
    assert!(runner.ran().is_empty(), "no se debe lanzar ningún proceso");

    let events = harness.execute(
        22,
        upgrade_action("homebrew", PackageKind::Formula, "jq"),
        Vec::new(),
        false,
    );
    assert_eq!(tags(&events), vec!["error"]);
    assert!(error_message(&events).contains("el plan ha cambiado"));
    assert!(runner.ran().is_empty());
}

#[test]
fn execute_rejects_invalid_package_names() {
    let (harness, runner) = Harness::scripted();
    harness.scan();

    for name in ["--force", "-rf", "a/b..c", ""] {
        let events = harness.execute(
            30,
            install_action("homebrew", PackageKind::Formula, name),
            vec![String::new()],
            false,
        );
        assert_eq!(tags(&events), vec!["error"], "nombre {name:?}");
        assert!(
            error_message(&events).contains("nombre de paquete no válido"),
            "nombre {name:?}: {}",
            error_message(&events)
        );
    }
    assert!(runner.ran().is_empty(), "no se debe lanzar ningún proceso");
}

#[test]
fn execute_dry_run_simulates_without_spawning() {
    let (harness, runner) = Harness::scripted();
    harness.scan();

    let events = harness.execute(
        40,
        upgrade_action("homebrew", PackageKind::Formula, "jq"),
        vec!["/mock/homebrew upgrade jq".to_owned()],
        true,
    );
    assert_eq!(
        tags(&events),
        vec!["op_started", "op_stdout", "op_step_done", "op_finished"]
    );
    let stdout = events
        .iter()
        .find_map(|event| match &event.body {
            EventBody::OpStdout { text } => Some(text.clone()),
            _ => None,
        })
        .expect("op_stdout");
    assert_eq!(stdout, "dry-run: would run /mock/homebrew upgrade jq");
    let (exit_code, succeeded, failure) = step_outcome(&events);
    assert_eq!(exit_code, 0);
    assert!(succeeded);
    assert_eq!(failure, None);
    let (succeeded, cancelled, summary) = finished(&events);
    assert!(succeeded);
    assert!(!cancelled);
    assert_eq!(summary, "1/1 completados");
    assert!(runner.ran().is_empty(), "dry-run no debe lanzar procesos");
}

#[test]
fn execute_streams_progress_and_marks_real_stderr_as_error() {
    let (harness, runner) = Harness::scripted();
    runner.set(
        &["/mock/homebrew", "upgrade", "jq"],
        Script::ok("⠲ Bottle jq (1.8.0)  ## Downloading 1.2 MB/2.0 MB\n")
            .with_stderr("==> Upgrading jq"),
    );
    harness.scan();

    let events = harness.execute(
        50,
        upgrade_action("homebrew", PackageKind::Formula, "jq"),
        vec!["/mock/homebrew upgrade jq".to_owned()],
        false,
    );
    assert_eq!(
        tags(&events),
        vec![
            "op_started",
            "op_progress",
            "op_stdout",
            "op_progress",
            "op_stderr",
            "op_step_done",
            "op_finished",
        ]
    );

    let progress = op_progress(&events);
    assert!(progress[0].label.contains("jq"), "{:?}", progress[0]);
    let fraction = progress[0].fraction.expect("fracción de descarga");
    assert!((fraction - 0.6).abs() < 1e-9, "fracción {fraction}");
    assert_eq!(progress[0].percent_text.as_deref(), Some("60%"));

    let stderr = op_stderr(&events);
    assert_eq!(stderr.len(), 1);
    assert_eq!(stderr[0].0, "==> Upgrading jq");
    assert!(!stderr[0].1, "una línea de progreso no es un error");

    let (exit_code, succeeded, failure) = step_outcome(&events);
    assert_eq!(exit_code, 0);
    assert!(succeeded);
    assert_eq!(failure, None);
    let (succeeded, cancelled, _) = finished(&events);
    assert!(succeeded);
    assert!(!cancelled);
    assert_eq!(
        runner.ran(),
        vec![vec![
            "/mock/homebrew".to_owned(),
            "upgrade".to_owned(),
            "jq".to_owned()
        ]]
    );

    // A real error on stderr is flagged and a non-zero exit makes the step fail.
    runner.set(
        &["/mock/npm", "upgrade", "typescript"],
        Script::ok("")
            .with_stderr("Error: EACCES: permission denied")
            .with_exit_code(1),
    );
    let events = harness.execute(
        51,
        upgrade_action("npm", PackageKind::GlobalPackage, "typescript"),
        vec!["/mock/npm upgrade typescript".to_owned()],
        false,
    );
    let stderr = op_stderr(&events);
    assert_eq!(stderr.len(), 1);
    assert!(stderr[0].1, "un error real de stderr debe marcarse");
    let (exit_code, succeeded, _) = step_outcome(&events);
    assert_eq!(exit_code, 1);
    assert!(!succeeded);
    let (succeeded, cancelled, summary) = finished(&events);
    assert!(!succeeded);
    assert!(!cancelled);
    assert_eq!(summary, "0/1 completados");
}

#[test]
fn execute_rejects_an_empty_plan() {
    let (harness, runner) = Harness::scripted();
    harness.scan();

    let events = harness.execute(
        60,
        Action::UpgradeAll {
            provider: Some("pnpm".to_owned()),
        },
        Vec::new(),
        false,
    );
    assert_eq!(tags(&events), vec!["error"]);
    assert!(error_message(&events).contains("no hay actualizaciones pendientes"));
    assert!(runner.ran().is_empty());
}

#[test]
fn cancel_stops_the_active_operation() {
    let runner: Arc<dyn CommandRunning> = Arc::new(BlockingRunner);
    let harness = Harness::new(
        demo_providers(),
        Arc::clone(&runner),
        Arc::clone(&runner),
    );
    harness.scan();
    harness.clear();

    let action = upgrade_action("homebrew", PackageKind::Formula, "jq");
    let expected = vec!["/mock/homebrew upgrade jq".to_owned()];
    harness.server.handle(Request::Execute {
        id: 70,
        action: action.clone(),
        expected_commands: expected.clone(),
        dry_run: false,
    });
    harness.wait_for(
        |events| {
            events
                .iter()
                .any(|event| matches!(event.body, EventBody::OpStarted { .. }))
        },
        "op_started",
    );

    harness.server.handle(Request::Cancel { id: 71 });
    let events = harness.wait_for(
        |events| {
            events
                .iter()
                .any(|event| matches!(event.body, EventBody::OpFinished { .. }))
        },
        "op_finished",
    );
    let (exit_code, succeeded, failure) = step_outcome(&events);
    assert_eq!(exit_code, -1);
    assert!(!succeeded);
    assert_eq!(failure.as_deref(), Some("cancelado"));
    let (succeeded, cancelled, _) = finished(&events);
    assert!(!succeeded);
    assert!(cancelled);

    // The engine frees the slot once the cancelled worker settles.
    let mut attempts = 0;
    loop {
        harness.clear();
        harness.server.handle(Request::Execute {
            id: 72,
            action: action.clone(),
            expected_commands: expected.clone(),
            dry_run: true,
        });
        let events = harness.wait_for(
            |events| {
                events.iter().any(|event| {
                    matches!(
                        event.body,
                        EventBody::OpFinished { .. } | EventBody::Error { .. }
                    )
                })
            },
            "fin de la operación de comprobación",
        );
        if events
            .iter()
            .any(|event| matches!(event.body, EventBody::OpFinished { .. }))
        {
            let (succeeded, cancelled, _) = finished(&events);
            assert!(succeeded);
            assert!(!cancelled);
            break;
        }
        attempts += 1;
        assert!(attempts < 100, "el motor sigue ocupado tras cancelar");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn curl_plan_rejects_unknown_installers() {
    let (harness, _) = Harness::scripted();
    let events = harness.plan(
        80,
        Action::CurlInstall {
            installer_id: "not-real".to_owned(),
        },
    );
    assert_eq!(tags(&events), vec!["error"]);
    assert!(error_message(&events).contains("lista blanca"));
}

#[test]
fn execute_runs_catalog_installers_through_the_allowlist() {
    let (harness, runner) = Harness::scripted();
    harness.scan();
    let magpie = CurlCatalog::entries()
        .into_iter()
        .find(|entry| entry.id == "magpie")
        .expect("magpie en el catálogo");
    let command = CurlCatalog::plan(&magpie).expect("plan del instalador");
    runner.set(&command.argv, Script::ok("installed magpie\n"));

    let events = harness.execute(
        110,
        Action::CurlInstall {
            installer_id: "magpie".to_owned(),
        },
        vec![command.display()],
        false,
    );
    let (succeeded, cancelled, summary) = finished(&events);
    assert!(succeeded, "eventos: {:?}", tags(&events));
    assert!(!cancelled);
    assert_eq!(summary, "1/1 completados");
    assert_eq!(runner.ran(), vec![command.argv.clone()]);
}

#[test]
fn details_and_search_use_the_providers() {
    let (harness, _) = Harness::scripted();
    harness.scan();
    harness.clear();

    harness.server.handle(Request::Details {
        id: 90,
        provider: "homebrew".to_owned(),
        kind: PackageKind::Formula,
        name: "jq".to_owned(),
    });
    let events = harness.snapshot();
    assert_eq!(tags(&events), vec!["details"]);
    match &events[0].body {
        EventBody::Details {
            package_id,
            details,
        } => {
            assert_eq!(package_id, "homebrew\tformula\tjq");
            assert_eq!(details.summary, "Detalles de jq");
            assert_eq!(details.homepage.as_deref(), Some("https://example.test"));
            assert_eq!(details.dependencies, vec!["oniguruma".to_owned()]);
        }
        other => panic!("se esperaba details, llegó {other:?}"),
    }

    harness.clear();
    harness.server.handle(Request::Search {
        id: 91,
        provider: "npm".to_owned(),
        query: "vite".to_owned(),
    });
    let events = harness.snapshot();
    assert_eq!(tags(&events), vec!["search_results"]);
    match &events[0].body {
        EventBody::SearchResults {
            provider,
            query,
            items,
        } => {
            assert_eq!(provider, "npm");
            assert_eq!(query, "vite");
            assert_eq!(items[0].name, "vite-tool");
            assert_eq!(items[0].provider, "npm");
        }
        other => panic!("se esperaba search_results, llegó {other:?}"),
    }
}

#[test]
fn real_homebrew_provider_plans_and_executes_through_the_engine() {
    const OUTDATED: &str = r#"{"formulae":[{"name":"jq","installed_versions":["1.7.1"],"current_version":"1.8.0","pinned":false}],"casks":[]}"#;
    let runner = Arc::new(ScriptedRunner::new());
    runner.set(
        &["/opt/homebrew/bin/brew", "--version"],
        Script::ok("Homebrew 4.4.0\n"),
    );
    runner.set(
        &["/opt/homebrew/bin/brew", "list", "--formula", "--versions"],
        Script::ok("jq 1.7.1\n"),
    );
    runner.set(
        &["/opt/homebrew/bin/brew", "list", "--cask", "--versions"],
        Script::ok(""),
    );
    runner.set(
        &["/opt/homebrew/bin/brew", "outdated", "--json=v2"],
        Script::ok(OUTDATED),
    );
    runner.set(
        &[
            "/opt/homebrew/bin/brew",
            "install",
            "--formula",
            "--",
            "fd",
        ],
        Script::ok("🍺  /opt/homebrew/Cellar/fd/10.2.0: 12 files\n"),
    );

    let mut paths = HashMap::new();
    paths.insert("brew".to_owned(), "/opt/homebrew/bin/brew".to_owned());
    let locator = StaticLocator::new(paths);
    let shared = SharedRunner(Arc::clone(&runner));
    let providers: Vec<Box<dyn PackageProvider>> =
        vec![Box::new(HomebrewProvider::new(locator, shared.clone()))];
    let provider_runner: Arc<dyn CommandRunning> = Arc::new(shared.clone());
    let shell_runner: Arc<dyn CommandRunning> =
        Arc::new(AllowlistedShellRunner::new(CurlCatalog::commands(), shared));
    let harness = Harness::new(providers, provider_runner, shell_runner);

    let events = harness.scan();
    let snapshots = snapshots(&events);
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].status, "available");
    assert_eq!(snapshots[0].version.as_deref(), Some("Homebrew 4.4.0"));
    assert_eq!(snapshots[0].package_count, 1);
    let upgrades = upgrades(&events);
    assert_eq!(upgrades[0].name, "jq");
    assert_eq!(upgrades[0].available_version, "1.8.0");

    let display = "/opt/homebrew/bin/brew install --formula -- fd";
    let events = harness.plan(100, install_action("homebrew", PackageKind::Formula, "fd"));
    let (_, _, commands) = plan_body(&events);
    assert_eq!(commands[0].display, display);
    assert_eq!(
        commands[0].argv,
        vec![
            "/opt/homebrew/bin/brew".to_owned(),
            "install".to_owned(),
            "--formula".to_owned(),
            "--".to_owned(),
            "fd".to_owned()
        ]
    );

    let events = harness.execute(
        101,
        install_action("homebrew", PackageKind::Formula, "fd"),
        vec![display.to_owned()],
        false,
    );
    let (succeeded, cancelled, summary) = finished(&events);
    assert!(succeeded, "eventos: {:?}", tags(&events));
    assert!(!cancelled);
    assert_eq!(summary, "1/1 completados");
    assert_eq!(
        runner.ran().last(),
        Some(&vec![
            "/opt/homebrew/bin/brew".to_owned(),
            "install".to_owned(),
            "--formula".to_owned(),
            "--".to_owned(),
            "fd".to_owned()
        ])
    );
}

#[test]
fn invalid_package_names_are_rejected_before_planning() {
    assert!(!PackageName::is_valid("--force"));
    assert!(!PackageName::is_valid("-rf"));
    assert!(PackageName::is_valid("jq"));
}

#[test]
fn tap_qualified_homebrew_upgrade_resolves_against_short_installed_name() {
    let runner = Arc::new(ScriptedRunner::new());
    runner.set(
        &["/opt/homebrew/bin/brew", "--version"],
        Script::ok("Homebrew 4.4.0\n"),
    );
    runner.set(
        &["/opt/homebrew/bin/brew", "list", "--formula", "--versions"],
        Script::ok("opencode-v2 2.5.0\n"),
    );
    runner.set(
        &["/opt/homebrew/bin/brew", "list", "--cask", "--versions"],
        Script::ok(""),
    );
    runner.set(
        &["/opt/homebrew/bin/brew", "outdated", "--json=v2"],
        Script::ok(
            r#"{"formulae":[{"name":"anomalyco/tap/opencode-v2","installed_versions":["2.5.0"],"current_version":"2.5.1","pinned":false}],"casks":[]}"#,
        ),
    );
    runner.set(
        &[
            "/opt/homebrew/bin/brew",
            "upgrade",
            "--formula",
            "--",
            "anomalyco/tap/opencode-v2",
        ],
        Script::ok("==> Upgrading anomalyco/tap/opencode-v2\n"),
    );

    let mut paths = HashMap::new();
    paths.insert("brew".to_owned(), "/opt/homebrew/bin/brew".to_owned());
    let locator = StaticLocator::new(paths);
    let shared = SharedRunner(Arc::clone(&runner));
    let providers: Vec<Box<dyn PackageProvider>> =
        vec![Box::new(HomebrewProvider::new(locator, shared.clone()))];
    let provider_runner: Arc<dyn CommandRunning> = Arc::new(shared.clone());
    let shell_runner: Arc<dyn CommandRunning> =
        Arc::new(AllowlistedShellRunner::new(CurlCatalog::commands(), shared));
    let harness = Harness::new(providers, provider_runner, shell_runner);

    harness.scan();

    let display = "/opt/homebrew/bin/brew upgrade --formula -- anomalyco/tap/opencode-v2";
    let events = harness.plan(
        200,
        upgrade_action("homebrew", PackageKind::Formula, "anomalyco/tap/opencode-v2"),
    );
    assert_eq!(tags(&events), vec!["plan"]);
    let (_, _, commands) = plan_body(&events);
    assert_eq!(commands[0].display, display);

    let events = harness.execute(
        201,
        upgrade_action("homebrew", PackageKind::Formula, "anomalyco/tap/opencode-v2"),
        vec![display.to_owned()],
        false,
    );
    let (succeeded, cancelled, _) = finished(&events);
    assert!(succeeded);
    assert!(!cancelled);
}

#[test]
fn secret_text_redacts_debug_output() {
    let secret = SecretText::new("hunter2-super-secret");
    let rendered = format!("{secret:?}");
    assert!(!rendered.contains("hunter2"));
    assert!(rendered.contains("REDACTED"));
}

#[test]
fn sudo_execute_without_cached_ticket_prompts_before_spawning_step() {
    let (harness, runner) = Harness::scripted_with(vec![Box::new(provider_with_upgrades(
        "pacman",
        "Pacman",
        &["alpha"],
        true,
    ))]);
    harness.scan();
    runner.set(
        &["sudo", "-n", "-v"],
        Script::ok("")
            .with_stderr("sudo: a password is required\n")
            .with_exit_code(1),
    );
    runner.set(&pacman_argv(), Script::ok(""));

    let action = Action::UpgradeAll {
        provider: Some("pacman".to_owned()),
    };
    let events = harness.execute(
        210,
        action,
        vec![PACMAN_UPGRADE_DISPLAY.to_owned()],
        false,
    );
    assert_eq!(tags(&events), vec!["error"]);
    assert!(matches!(
        &events[0].body,
        EventBody::Error { message } if message == SUDO_AUTH_REQUIRED_ERROR
    ));
    assert_eq!(
        runner.ran(),
        vec![vec!["sudo".to_owned(), "-n".to_owned(), "-v".to_owned()]]
    );
}

#[test]
fn sudo_execute_with_wrong_password_fails_without_spawning_or_leaking_secret() {
    let (harness, runner) = Harness::scripted_with(vec![Box::new(provider_with_upgrades(
        "pacman",
        "Pacman",
        &["alpha"],
        true,
    ))]);
    harness.scan();
    runner.set(
        &["sudo", "-S", "-p", "", "-v"],
        Script::ok("")
            .with_stderr("Sorry, try again.\n")
            .with_exit_code(1),
    );
    runner.set(&pacman_argv(), Script::ok(""));

    let action = Action::UpgradeAll {
        provider: Some("pacman".to_owned()),
    };
    let events = harness.execute_with_password(
        211,
        action,
        vec![PACMAN_UPGRADE_DISPLAY.to_owned()],
        false,
        Some(SecretText::new("wrong-secret-xyz")),
    );
    assert_eq!(tags(&events), vec!["error"]);
    assert!(matches!(
        &events[0].body,
        EventBody::Error { message } if message == SUDO_AUTH_FAILED_ERROR
    ));
    let wire = serde_json::to_string(&events).expect("serializar eventos");
    assert!(!wire.contains("wrong-secret-xyz"));
    let stdin_log = runner.received_stdin();
    assert_eq!(stdin_log.len(), 1);
    assert_eq!(
        stdin_log[0].0,
        vec!["sudo", "-S", "-p", "", "-v"]
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    );
    assert_eq!(stdin_log[0].1.as_deref(), Some(b"wrong-secret-xyz\n".as_slice()));
}

#[test]
fn sudo_execute_with_valid_password_uses_cached_ticket_without_piping_to_tool() {
    let (harness, runner) = Harness::scripted_with(vec![Box::new(provider_with_upgrades(
        "pacman",
        "Pacman",
        &["alpha"],
        true,
    ))]);
    harness.scan();
    runner.set(&["sudo", "-S", "-p", "", "-v"], Script::ok(""));
    runner.set(&["sudo", "-n", "-v"], Script::ok(""));
    runner.set(&pacman_argv(), Script::ok("upgraded\n"));

    let action = Action::UpgradeAll {
        provider: Some("pacman".to_owned()),
    };
    let events = harness.execute_with_password(
        212,
        action,
        vec![PACMAN_UPGRADE_DISPLAY.to_owned()],
        false,
        Some(SecretText::new("valid-pass-123")),
    );
    let (succeeded, cancelled, summary) = finished(&events);
    assert!(succeeded);
    assert!(!cancelled);
    assert_eq!(summary, "1/1 completados");
    let wire = serde_json::to_string(&events).expect("serializar eventos");
    assert!(!wire.contains("valid-pass-123"));
    let stdin_log = runner.received_stdin();
    assert_eq!(stdin_log.len(), 3);
    assert_eq!(stdin_log[0].1.as_deref(), Some(b"valid-pass-123\n".as_slice()));
    assert_eq!(stdin_log[1].1, None);
    assert_eq!(stdin_log[2].0, pacman_argv());
    assert_eq!(stdin_log[2].1, None);
}

#[test]
fn sudo_execute_falls_back_to_per_step_stdin_when_sudoers_does_not_cache() {
    let (harness, runner) = Harness::scripted_with(vec![Box::new(provider_with_upgrades(
        "pacman",
        "Pacman",
        &["alpha"],
        true,
    ))]);
    harness.scan();
    runner.set(&["sudo", "-S", "-p", "", "-v"], Script::ok(""));
    runner.set(&["sudo", "-n", "-v"], Script::ok("").with_exit_code(1));
    let rewritten_pacman: Vec<String> = [
        "sudo",
        "-S",
        "-p",
        "",
        "--",
        "pacman",
        "-Syu",
        "--noconfirm",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    runner.set(&rewritten_pacman, Script::ok("upgraded\n"));

    let action = Action::UpgradeAll {
        provider: Some("pacman".to_owned()),
    };
    let events = harness.execute_with_password(
        213,
        action,
        vec![PACMAN_UPGRADE_DISPLAY.to_owned()],
        false,
        Some(SecretText::new("no-cache-pass")),
    );
    let (succeeded, cancelled, summary) = finished(&events);
    assert!(succeeded);
    assert!(!cancelled);
    assert_eq!(summary, "1/1 completados");
    let wire = serde_json::to_string(&events).expect("serializar eventos");
    assert!(!wire.contains("no-cache-pass"));
    // OpStarted still shows the exact confirmed command, never the rewritten stdin flag or secret.
    assert!(events.iter().any(|event| matches!(
        &event.body,
        EventBody::OpStarted { display, .. } if display == PACMAN_UPGRADE_DISPLAY
    )));
    let stdin_log = runner.received_stdin();
    assert_eq!(stdin_log.len(), 3);
    assert_eq!(stdin_log[2].0, rewritten_pacman);
    assert_eq!(stdin_log[2].1.as_deref(), Some(b"no-cache-pass\n".as_slice()));
}
