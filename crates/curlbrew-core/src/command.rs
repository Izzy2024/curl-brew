//! Planned commands, events, cancellation and the [`CommandRunning`] trait.
//!
//! Ported from `Sources/CellarCore/CommandRunner.swift` (contract layer).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

/// Defaults for isolated command execution.
pub struct CommandDefaults;

impl CommandDefaults {
    /// Package-manager commands run in a private user-owned directory (`0700`) so a tool that
    /// walks upward looking for `package.json` or `.npmrc` cannot target the user's project or a
    /// world-writable shared directory.
    pub fn isolated_directory() -> &'static str {
        static DIR: OnceLock<String> = OnceLock::new();
        DIR.get_or_init(|| {
            let path = std::env::temp_dir().join("curlbrew-isolated");
            let _ = std::fs::create_dir_all(&path);
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));
            path.to_string_lossy().into_owned()
        })
    }
}

/// Cooperative cancellation flag shared between the UI and running commands.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedCommand {
    pub argv: Vec<String>,
    pub summary: String,
    pub environment: BTreeMap<String, String>,
    pub working_directory: Option<String>,
    pub allocate_pty: bool,
}

impl PlannedCommand {
    pub fn new(argv: Vec<String>, summary: impl Into<String>) -> Self {
        Self {
            argv,
            summary: summary.into(),
            environment: BTreeMap::new(),
            working_directory: None,
            allocate_pty: false,
        }
    }

    pub fn with_env(mut self, env: BTreeMap<String, String>) -> Self {
        self.environment = env;
        self
    }

    pub fn with_working_directory(mut self, dir: Option<String>) -> Self {
        self.working_directory = dir;
        self
    }

    pub fn with_pty(mut self, allocate_pty: bool) -> Self {
        self.allocate_pty = allocate_pty;
        self
    }

    pub fn display(&self) -> String {
        self.argv
            .iter()
            .map(|arg| Self::quote(arg))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn quote(arg: &str) -> String {
        let needs_quotes = arg.is_empty()
            || arg
                .chars()
                .any(|c| c.is_whitespace() || c == '"' || c == '\'');
        if !needs_quotes {
            return arg.to_owned();
        }
        let escaped = arg.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperationEvent {
    Started,
    Stdout(String),
    Stderr(String),
    Finished(i32),
    Failed(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub failure: Option<String>,
}

impl CommandResult {
    pub fn succeeded(&self) -> bool {
        self.failure.is_none() && self.exit_code == Some(0)
    }
}

/// Executes a [`PlannedCommand`], streaming [`OperationEvent`]s to `on_event`.
pub trait CommandRunning: Send + Sync {
    fn run_streaming(
        &self,
        command: &PlannedCommand,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(OperationEvent),
    );

    fn collect(&self, command: &PlannedCommand) -> CommandResult {
        self.collect_with_cancel(command, &CancelToken::new())
    }

    fn collect_with_cancel(&self, command: &PlannedCommand, cancel: &CancelToken) -> CommandResult {
        let mut result = CommandResult::default();
        self.run_streaming(command, cancel, &mut |event| match event {
            OperationEvent::Started => {}
            OperationEvent::Stdout(text) => result.stdout.push_str(&text),
            OperationEvent::Stderr(text) => result.stderr.push_str(&text),
            OperationEvent::Finished(code) => result.exit_code = Some(code),
            OperationEvent::Failed(message) => result.failure = Some(message),
        });
        if cancel.is_cancelled() && result.failure.is_none() && result.exit_code.is_none() {
            result.failure = Some("cancelado".to_owned());
        }
        result
    }
}
