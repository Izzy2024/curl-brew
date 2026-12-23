//! Planned commands, events, cancellation and the [`CommandRunning`] trait.
//!
//! Ported from `Sources/CellarCore/CommandRunner.swift` (contract layer).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

/// Defaults for isolated command execution.
pub struct CommandDefaults;

impl CommandDefaults {
    /// Path of the isolated directory, without touching the filesystem.
    pub fn isolated_path() -> std::path::PathBuf {
        std::env::temp_dir().join("curlbrew-isolated")
    }

    /// Package-manager commands run in a private user-owned directory (`0700`) so a tool that
    /// walks upward looking for `package.json` or `.npmrc` cannot target the user's project or a
    /// world-writable shared directory.
    ///
    /// Returns `None` when the path is not safe to use as a sandbox: a pre-existing path that is
    /// a symlink, owned by another user, or not a directory is refused instead of silently
    /// reused. Both callers treat `None` as "run without changing directory" — no isolation is
    /// better than isolation inside a directory someone else controls.
    pub fn isolated_directory() -> Option<&'static str> {
        static DIR: LazyLock<Option<String>> = LazyLock::new(|| {
            CommandDefaults::prepare_isolated(&CommandDefaults::isolated_path())
                .map(|path| path.to_string_lossy().into_owned())
        });
        DIR.as_deref()
    }

    /// Creates and validates the sandbox at `path`. `None` means "do not use it".
    fn prepare_isolated(path: &std::path::Path) -> Option<std::path::PathBuf> {
        // `create_dir` (not `create_dir_all`) does not follow a symlink planted in place of the
        // directory, and `AlreadyExists` is the only case where an existing path is reused.
        let created = match std::fs::create_dir(path) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(_) => return None,
        };
        // `symlink_metadata` does not follow links, so a planted symlink is caught here.
        let metadata = std::fs::symlink_metadata(path).ok()?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return None;
        }
        if !Self::owned_by_current_user(&metadata) {
            return None;
        }
        // Tighten a directory we created, or one a previous run left wider than intended.
        let mode = metadata.permissions().mode() & 0o777;
        if (created || mode & 0o077 != 0)
            && std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).is_err()
        {
            return None;
        }
        Some(path.to_path_buf())
    }

    fn owned_by_current_user(metadata: &std::fs::Metadata) -> bool {
        use std::os::unix::fs::MetadataExt;
        match current_uid() {
            Some(uid) => metadata.uid() == uid,
            // Cannot tell: refuse rather than trust a directory of unknown owner.
            None => false,
        }
    }
}

/// Real uid of this process; `None` when it cannot be read.
fn current_uid() -> Option<u32> {
    let status = std::fs::read_to_string("/proc/self/status").ok();
    if let Some(status) = status
        && let Some(line) = status.lines().find(|line| line.starts_with("Uid:"))
        && let Some(raw) = line.split_whitespace().nth(1)
    {
        return raw.parse().ok();
    }
    // macOS and everything else Unix: the owner of $TMPDIR is this user.
    let probe = std::env::temp_dir();
    std::fs::metadata(probe).ok().map(|metadata| {
        use std::os::unix::fs::MetadataExt;
        metadata.uid()
    })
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

    /// Runs `command` while writing optional `stdin` bytes to a private child pipe and closing
    /// it immediately so the child sees EOF. Implementations that do not support stdin ignore it.
    fn run_streaming_with_stdin(
        &self,
        command: &PlannedCommand,
        stdin: Option<&[u8]>,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(OperationEvent),
    ) {
        let _ = stdin;
        self.run_streaming(command, cancel, on_event);
    }

    fn collect(&self, command: &PlannedCommand) -> CommandResult {
        self.collect_with_cancel(command, &CancelToken::new())
    }

    fn collect_with_cancel(&self, command: &PlannedCommand, cancel: &CancelToken) -> CommandResult {
        self.collect_with_stdin(command, None, cancel)
    }

    fn collect_with_stdin(
        &self,
        command: &PlannedCommand,
        stdin: Option<&[u8]>,
        cancel: &CancelToken,
    ) -> CommandResult {
        let mut result = CommandResult::default();
        self.run_streaming_with_stdin(command, stdin, cancel, &mut |event| match event {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_created_sandbox_is_private_to_this_user() {
        let work = tempfile::tempdir().expect("tempdir");
        let path = work.path().join("sandbox");
        let prepared = CommandDefaults::prepare_isolated(&path).expect("sandbox válido");
        assert_eq!(prepared, path);
        let mode = std::fs::metadata(&path)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn a_planted_symlink_is_refused_instead_of_followed() {
        let work = tempfile::tempdir().expect("tempdir");
        let attacker = work.path().join("attacker");
        std::fs::create_dir_all(&attacker).expect("attacker dir");
        let path = work.path().join("sandbox");
        std::os::unix::fs::symlink(&attacker, &path).expect("symlink");

        assert_eq!(CommandDefaults::prepare_isolated(&path), None);
        // El enlace sigue apuntando al directorio del atacante: no se ha escrito nada dentro.
        assert_eq!(
            std::fs::read_dir(&attacker).expect("leer").count(),
            0,
            "un sandbox rechazado no debe tocar a quien lo plantó"
        );
    }

    #[test]
    fn a_dangling_symlink_is_refused() {
        let work = tempfile::tempdir().expect("tempdir");
        let path = work.path().join("sandbox");
        std::os::unix::fs::symlink(work.path().join("does-not-exist"), &path).expect("symlink");
        assert_eq!(CommandDefaults::prepare_isolated(&path), None);
    }

    #[test]
    fn a_regular_file_in_the_way_is_refused() {
        let work = tempfile::tempdir().expect("tempdir");
        let path = work.path().join("sandbox");
        std::fs::write(&path, b"not a directory").expect("file");
        assert_eq!(CommandDefaults::prepare_isolated(&path), None);
    }

    #[test]
    fn a_world_writable_sandbox_from_an_older_run_is_tightened() {
        let work = tempfile::tempdir().expect("tempdir");
        let path = work.path().join("sandbox");
        std::fs::create_dir(&path).expect("dir");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o777)).expect("chmod");

        CommandDefaults::prepare_isolated(&path).expect("sandbox reutilizable");
        let mode = std::fs::metadata(&path)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700, "se cierra a 0700 antes de usarlo");
    }

    #[test]
    fn a_private_directory_is_reused_without_being_recreated() {
        let work = tempfile::tempdir().expect("tempdir");
        let path = work.path().join("sandbox");
        std::fs::create_dir(&path).expect("dir");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).expect("chmod");
        // Un archivo de una ejecución anterior debe sobrevivir: el sandbox se reutiliza.
        std::fs::write(path.join("marker"), b"x").expect("marker");

        CommandDefaults::prepare_isolated(Path::new(&path)).expect("sandbox reutilizable");
        assert!(path.join("marker").is_file());
    }
}
