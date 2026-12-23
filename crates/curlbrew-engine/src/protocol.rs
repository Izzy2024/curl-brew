//! Strict NDJSON wire protocol shared with the TypeScript CLI.
//!
//! Every message is a single JSON object terminated by `\n`; `stderr` is reserved for
//! diagnostics. [`Request`] is what the CLI writes to stdin and [`Event`] is what the engine
//! writes to stdout.

use curlbrew_core::{
    DownloadProgress, InstalledPackage, PackageDetails, PackageKind, PackageUpgrade,
    PlannedCommand, ProviderAvailability, ProviderId, RemotePackage,
};
use curlbrew_providers::{CurlInstallerStatus, CurlPresence};
use serde::{Deserialize, Serialize};

/// Sensitive text (such as a `sudo` password) that is redacted in `Debug` and zeroed on drop.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretText {
    bytes: Vec<u8>,
}

impl SecretText {
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            bytes: value.into().into_bytes(),
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

impl Drop for SecretText {
    fn drop(&mut self) {
        self.bytes.fill(0);
        self.bytes.clear();
    }
}

impl std::fmt::Debug for SecretText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("\"[REDACTED]\"")
    }
}

impl Serialize for SecretText {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match std::str::from_utf8(&self.bytes) {
            Ok(text) => serializer.serialize_str(text),
            Err(_) => serializer.serialize_str(&String::from_utf8_lossy(&self.bytes)),
        }
    }
}

impl<'de> Deserialize<'de> for SecretText {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Ok(Self {
            bytes: text.into_bytes(),
        })
    }
}

/// One request from the CLI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Ping: reports the engine version and the provider order.
    Hello { id: u64 },
    /// Full inventory scan; streams snapshots, packages, installers and upgrades.
    Scan { id: u64 },
    /// Lazy package details for an installed package.
    Details {
        id: u64,
        provider: String,
        kind: PackageKind,
        name: String,
    },
    /// Remote search for installing a package.
    Search {
        id: u64,
        provider: String,
        query: String,
    },
    /// Plan an action without executing it.
    Plan { id: u64, action: Action },
    /// Re-plan `action`, verify `expected_commands`, then run it.
    Execute {
        id: u64,
        action: Action,
        expected_commands: Vec<String>,
        #[serde(default)]
        dry_run: bool,
    },
    /// Re-plan `action`, verify `expected_commands`, validate `sudo_password`, then run it.
    ExecuteSudo {
        id: u64,
        action: Action,
        expected_commands: Vec<String>,
        #[serde(default)]
        dry_run: bool,
        sudo_password: SecretText,
    },
    /// Cancel the running scan or execution through its [`CancelToken`](curlbrew_core::CancelToken).
    Cancel { id: u64 },
}

impl Request {
    /// The request id, used to correlate every event it produces.
    pub fn id(&self) -> u64 {
        match self {
            Self::Hello { id }
            | Self::Scan { id }
            | Self::Details { id, .. }
            | Self::Search { id, .. }
            | Self::Plan { id, .. }
            | Self::Execute { id, .. }
            | Self::ExecuteSudo { id, .. }
            | Self::Cancel { id } => *id,
        }
    }
}

/// One explicitly selected package in a batch upgrade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectedPackageDto {
    pub provider: String,
    pub pkg_kind: PackageKind,
    pub name: String,
}

/// A semantic action the CLI can plan and execute.
///
/// The payload never contains a command line: the engine resolves it through the provider or
/// the allowlisted curl catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    Upgrade {
        provider: String,
        pkg_kind: PackageKind,
        name: String,
    },
    Uninstall {
        provider: String,
        pkg_kind: PackageKind,
        name: String,
    },
    Install {
        provider: String,
        pkg_kind: PackageKind,
        name: String,
    },
    /// `provider: null` means every provider with pending updates.
    UpgradeAll {
        #[serde(default)]
        provider: Option<String>,
    },
    UpgradeSelected {
        items: Vec<SelectedPackageDto>,
    },
    CurlInstall {
        installer_id: String,
    },
    CurlUninstall {
        installer_id: String,
    },
}

/// One event written to stdout, tagged by `event` and correlated by `id`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Event {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    #[serde(flatten)]
    pub body: EventBody,
}

impl Event {
    pub fn new(id: Option<u64>, body: EventBody) -> Self {
        Self { id, body }
    }
}

/// The event payloads of the shared contract.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum EventBody {
    Hello {
        version: String,
        providers: Vec<String>,
    },
    ScanProgress {
        stage: String,
        current: String,
    },
    ProviderSnapshot {
        snapshot: ProviderSnapshotDto,
    },
    Packages {
        provider: String,
        items: Vec<PackageDto>,
    },
    Installers {
        items: Vec<InstallerDto>,
    },
    Upgrades {
        items: Vec<UpgradeDto>,
    },
    ScanDone {
        cancelled: bool,
    },
    Details {
        package_id: String,
        details: DetailsDto,
    },
    SearchResults {
        provider: String,
        query: String,
        items: Vec<RemotePackageDto>,
    },
    Plan {
        title: String,
        warning: Option<String>,
        commands: Vec<CommandDto>,
    },
    OpStarted {
        index: usize,
        total: usize,
        display: String,
        summary: String,
    },
    OpStdout {
        text: String,
    },
    OpStderr {
        text: String,
        is_error: bool,
    },
    OpProgress {
        progress: ProgressDto,
    },
    OpStepDone {
        index: usize,
        exit_code: i32,
        succeeded: bool,
        failure: Option<String>,
    },
    OpFinished {
        succeeded: bool,
        cancelled: bool,
        summary: String,
    },
    Error {
        message: String,
    },
}

/// One provider's presence and inventory summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderSnapshotDto {
    pub id: String,
    pub name: String,
    /// `"available"`, `"missing"` or `"failed"`.
    pub status: String,
    pub version: Option<String>,
    pub binary: Option<String>,
    pub expected_binary: Option<String>,
    pub error: Option<String>,
    pub package_count: usize,
    pub load_error: Option<String>,
}

impl ProviderSnapshotDto {
    pub fn new(
        provider: &ProviderId,
        name: &str,
        availability: &ProviderAvailability,
        package_count: usize,
        load_error: Option<String>,
    ) -> Self {
        let mut snapshot = Self {
            id: provider.to_string(),
            name: name.to_owned(),
            status: "available".to_owned(),
            version: None,
            binary: None,
            expected_binary: None,
            error: None,
            package_count,
            load_error,
        };
        match availability {
            ProviderAvailability::Available { version, binary } => {
                snapshot.version = Some(version.clone());
                snapshot.binary = Some(binary.clone());
            }
            ProviderAvailability::Missing { expected_binary } => {
                snapshot.status = "missing".to_owned();
                snapshot.expected_binary = Some(expected_binary.clone());
            }
            ProviderAvailability::Failed { message } => {
                snapshot.status = "failed".to_owned();
                snapshot.error = Some(message.clone());
            }
        }
        snapshot
    }
}

/// One installed package row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageDto {
    pub id: String,
    pub name: String,
    pub version: String,
    pub provider: String,
    pub kind: PackageKind,
    pub summary: String,
    pub location: Option<String>,
}

impl From<&InstalledPackage> for PackageDto {
    fn from(package: &InstalledPackage) -> Self {
        Self {
            id: package.id.clone(),
            name: package.name.clone(),
            version: package.version.clone(),
            provider: package.provider.to_string(),
            kind: package.kind,
            summary: package.summary.clone(),
            location: package.location.clone(),
        }
    }
}

/// One remote search result row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemotePackageDto {
    pub id: String,
    pub name: String,
    pub version: String,
    pub summary: String,
    pub provider: String,
    pub kind: PackageKind,
}

impl From<&RemotePackage> for RemotePackageDto {
    fn from(package: &RemotePackage) -> Self {
        Self {
            id: package.id.clone(),
            name: package.name.clone(),
            version: package.version.clone(),
            summary: package.summary.clone(),
            provider: package.provider.to_string(),
            kind: package.kind,
        }
    }
}

/// One row of the allowlisted `curl` installer catalog with its detected presence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallerDto {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub command: String,
    pub docs_url: String,
    pub uninstall_command: Option<String>,
    pub installed: bool,
    pub path: Option<String>,
    pub version: Option<String>,
}

impl From<&CurlInstallerStatus> for InstallerDto {
    fn from(status: &CurlInstallerStatus) -> Self {
        let (installed, path, version) = match &status.presence {
            CurlPresence::Installed { path, version } => {
                (true, Some(path.clone()), version.clone())
            }
            CurlPresence::Missing => (false, None, None),
        };
        Self {
            id: status.installer.id.clone(),
            name: status.installer.name.clone(),
            summary: status.installer.summary.clone(),
            command: status.installer.command.clone(),
            docs_url: status.installer.docs_url.clone(),
            uninstall_command: status.installer.uninstall_command.clone(),
            installed,
            path,
            version,
        }
    }
}

/// One pending upgrade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeDto {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub kind: PackageKind,
    pub installed_version: String,
    pub available_version: String,
    pub pinned: bool,
}

impl From<&PackageUpgrade> for UpgradeDto {
    fn from(upgrade: &PackageUpgrade) -> Self {
        Self {
            id: upgrade.id.clone(),
            name: upgrade.name.clone(),
            provider: upgrade.provider.to_string(),
            kind: upgrade.kind,
            installed_version: upgrade.installed_version.clone(),
            available_version: upgrade.available_version.clone(),
            pinned: upgrade.pinned,
        }
    }
}

/// A planned command, shown verbatim to the user before execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandDto {
    pub display: String,
    pub summary: String,
    pub argv: Vec<String>,
}

impl From<&PlannedCommand> for CommandDto {
    fn from(command: &PlannedCommand) -> Self {
        Self {
            display: command.display(),
            summary: command.summary.clone(),
            argv: command.argv.clone(),
        }
    }
}

/// A parsed progress frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgressDto {
    pub label: String,
    pub fraction: Option<f64>,
    pub transferred_text: Option<String>,
    pub remaining_text: Option<String>,
    pub percent_text: Option<String>,
    pub cli_bar_line: String,
    pub is_finished: bool,
}

impl From<&DownloadProgress> for ProgressDto {
    fn from(progress: &DownloadProgress) -> Self {
        Self {
            label: progress.label.clone(),
            fraction: progress.fraction,
            transferred_text: progress.transferred_text.clone(),
            remaining_text: progress.remaining_text.clone(),
            percent_text: progress.percent_text.clone(),
            cli_bar_line: progress.cli_bar_line.clone(),
            is_finished: progress.is_finished,
        }
    }
}

/// Lazy package details.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetailsDto {
    pub summary: String,
    pub homepage: Option<String>,
    pub location: Option<String>,
    pub dependencies: Vec<String>,
    pub pinned: bool,
}

impl From<&PackageDetails> for DetailsDto {
    fn from(details: &PackageDetails) -> Self {
        Self {
            summary: details.summary.clone(),
            homepage: details.homepage.clone(),
            location: details.location.clone(),
            dependencies: details.dependencies.clone(),
            pinned: details.pinned,
        }
    }
}
