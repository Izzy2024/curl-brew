//! Curlbrew's domain core: package models, argv/PTY runner, ordering, progress parsing and update
//! feed validation.
//!
//! Ported from the Swift `CellarCore` module.

#![forbid(unsafe_code)]

pub mod batch;
pub mod command;
pub mod locator;
pub mod models;
pub mod ordering;
pub mod privileges;
pub mod process_runner;
pub mod progress;
pub mod scripted;
pub mod update_feed;

pub use batch::{UpgradeBatch, UpgradeBatchReport, UpgradeStep};
pub use command::{
    CancelToken, CommandDefaults, CommandResult, CommandRunning, OperationEvent, PlannedCommand,
};
pub use locator::{BinaryLocator, Locating, StaticLocator};
pub use models::{
    InstalledPackage, PackageDetails, PackageKind, PackageName, PackageProvider, PackageRef,
    PackageUpgrade, ProviderAvailability, ProviderFailure, ProviderId, RemotePackage, SearchText,
    package_identity,
};
pub use ordering::{PackageKindFilter, PackageOrdering, PackageSort, VersionText};
pub use privileges::is_effective_root;
pub use process_runner::ProcessCommandRunner;
pub use progress::{DownloadProgress, ProgressParser};
pub use scripted::{Script, ScriptedRunner};
pub use update_feed::{AppRelease, AppUpdateFailure, AppUpdateFeed};
