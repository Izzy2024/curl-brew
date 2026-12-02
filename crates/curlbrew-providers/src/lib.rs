//! Package manager providers and allowlisted curl installer catalog.
//!
//! Contract stubs live here so `curlbrew-app` compiles immediately; full implementations and tests
//! are owned by Lane 2 (`lane-providers`).

#![forbid(unsafe_code)]

use curlbrew_core::{
    BinaryLocator, CancelToken, CommandRunning, Locating, OperationEvent, PackageProvider,
    PlannedCommand, ProcessCommandRunner,
};
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CurlInstaller {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub command: String,
    pub docs_url: String,
    pub binary: Option<String>,
    pub home_relative_file: Option<String>,
    pub probe_paths: Vec<String>,
    pub uninstall_command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CurlPresence {
    Missing,
    Installed { path: String, version: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CurlInstallerStatus {
    pub installer: CurlInstaller,
    pub presence: CurlPresence,
}

impl CurlInstallerStatus {
    pub fn id(&self) -> &str {
        &self.installer.id
    }
}

pub struct CurlCatalog;

impl CurlCatalog {
    pub fn entries() -> Vec<CurlInstaller> {
        Vec::new()
    }

    pub fn commands() -> HashSet<String> {
        HashSet::new()
    }

    pub fn plan(_installer: &CurlInstaller) -> Option<PlannedCommand> {
        None
    }

    pub fn plan_uninstall(_installer: &CurlInstaller) -> Option<PlannedCommand> {
        None
    }

    pub fn status<L: Locating, R: CommandRunning>(
        _locator: &L,
        _runner: &R,
        _home: &str,
    ) -> Vec<CurlInstallerStatus> {
        Vec::new()
    }
}

pub struct AllowlistedShellRunner<R: CommandRunning> {
    pub allowed: HashSet<String>,
    inner: R,
}

impl<R: CommandRunning> AllowlistedShellRunner<R> {
    pub const REJECTED: &'static str = "rechazado: el comando no está en la lista blanca";

    pub fn new(allowed: HashSet<String>, inner: R) -> Self {
        Self { allowed, inner }
    }
}

impl<R: CommandRunning> CommandRunning for AllowlistedShellRunner<R> {
    fn run_streaming(
        &self,
        command: &PlannedCommand,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(OperationEvent),
    ) {
        let script = command.argv.get(2).map(String::as_str).unwrap_or("");
        let valid = command.argv.len() == 3
            && command.argv[0] == "/bin/zsh"
            && command.argv[1] == "-lc"
            && !script.contains('\n')
            && !script.contains('\r')
            && self.allowed.contains(script);
        if !valid {
            on_event(OperationEvent::Started);
            on_event(OperationEvent::Failed(Self::REJECTED.to_owned()));
            return;
        }
        self.inner.run_streaming(command, cancel, on_event);
    }
}

pub struct ProviderCatalog;

impl ProviderCatalog {
    pub fn make_all(
        _locator: BinaryLocator,
        _runner: ProcessCommandRunner,
    ) -> Vec<Box<dyn PackageProvider>> {
        Vec::new()
    }
}
