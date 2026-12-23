//! Direct OS process runner with optional PTY allocation and shell rejection.
//!
//! Ported 1:1 from `Sources/CellarCore/CommandRunner.swift` (`ProcessCommandRunner`),
//! without `unsafe`. Child output is pumped by two detached threads into an mpsc channel so
//! the caller's `on_event` runs serialized on one thread; the receive loop checks the
//! cancel token between events and kills the child when it fires.
//!
//! The pumps are detached rather than scoped because a cancellation must never block the
//! engine thread: a `sudo` child that is setuid-root cannot be signalled from here (`EPERM`),
//! and its pipes only reach EOF when the foreign process decides to exit.

use crate::command::{
    CancelToken, CommandDefaults, CommandRunning, OperationEvent, PlannedCommand,
};
use crate::locator::BinaryLocator;
use nix::pty::{Winsize, openpty};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

/// How often the receive loop wakes up to poll the cancel token.
const CANCEL_POLL: Duration = Duration::from_millis(50);
/// Chunk size for the stdout/stderr pumps.
const READ_CHUNK: usize = 4096;

/// Runs a [`PlannedCommand`] as a direct child process.
///
/// Refuses shells unless [`ProcessCommandRunner::allow_shell`] is set (the catalog-backed
/// allowlisted runner opts in); a direct runner must never interpret argv.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessCommandRunner {
    /// Direct runner refuses shells. The allowlisted shell runner opts in after matching
    /// the catalog.
    pub allow_shell: bool,
}

impl ProcessCommandRunner {
    /// Creates a runner; `allow_shell` opts in to running shell interpreters.
    pub fn new(allow_shell: bool) -> Self {
        Self { allow_shell }
    }

    /// `zsh`, `bash`, `sh` and `dash` by basename.
    fn is_shell(executable: &str) -> bool {
        matches!(
            Path::new(executable)
                .file_name()
                .and_then(|name| name.to_str()),
            Some("zsh" | "bash" | "sh" | "dash")
        )
    }

    /// True when the executable contains a separator, exists, is a regular file and has an
    /// execute bit.
    fn is_launchable(executable: &str) -> bool {
        use std::os::unix::fs::PermissionsExt;
        if !executable.contains('/') {
            return false;
        }
        match std::fs::metadata(executable) {
            Ok(metadata) => !metadata.is_dir() && metadata.permissions().mode() & 0o111 != 0,
            Err(_) => false,
        }
    }

    /// Replaces the inherited `PATH` with the merged, absolute-only search path so the child
    /// always finds Homebrew/pnpm/cargo tools.
    fn merged_environment_path() -> String {
        let path = std::env::var("PATH").unwrap_or_default();
        let home = std::env::var("HOME").unwrap_or_default();
        BinaryLocator::merged_search_paths(&path, &home).join(":")
    }

    /// Exit code convention: real exit codes as-is, signal deaths as `-signal`
    /// (e.g. `-15` for SIGTERM from a cancellation).
    fn exit_code(status: ExitStatus) -> i32 {
        status
            .code()
            .unwrap_or_else(|| -(status.signal().unwrap_or(0)))
    }

    /// Ensures `directory` can be used as the child's cwd.
    ///
    /// A vanished sandbox is recreated; anything else that is missing fails the command instead
    /// of letting the child inherit this process' working directory (which for a Finder launch
    /// is the user's home or project).
    fn ensure_working_directory(directory: &str) -> bool {
        let path = Path::new(directory);
        if path.is_dir() {
            return true;
        }
        if path != CommandDefaults::isolated_path() {
            return false;
        }
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path).is_ok()
            && std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).is_ok()
            && path.is_dir()
    }

    /// Pumps `reader` to EOF, sending one event per non-empty chunk.
    fn pump<R: Read>(reader: R, sender: Sender<OperationEvent>, tag: fn(String) -> OperationEvent) {
        let mut reader = reader;
        let mut buffer = [0u8; READ_CHUNK];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    let text = decode_chunk(&buffer[..read]);
                    if !text.is_empty() {
                        let _ = sender.send(tag(text));
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                // EIO on a PTY master after the child exits looks like an error.
                Err(_) => break,
            }
        }
    }

    /// Reads child stdout (PTY master or pipe) and stderr while polling `cancel`; returns
    /// the child's exit code. Events are forwarded through `on_event` serialized.
    ///
    /// The pumps run on detached threads: a child this process is not allowed to signal (a
    /// setuid-root `sudo`) would otherwise keep a scope join — and therefore the engine thread —
    /// waiting long after the cancellation.
    fn supervise(
        &self,
        mut child: Child,
        stdout: Box<dyn Read + Send>,
        stderr: Box<dyn Read + Send>,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(OperationEvent),
    ) -> io::Result<i32> {
        let (sender, receiver): (Sender<OperationEvent>, Receiver<OperationEvent>) =
            std::sync::mpsc::channel();
        let stderr_sender = sender.clone();
        let _ = std::thread::spawn(move || Self::pump(stdout, sender, OperationEvent::Stdout));
        let _ =
            std::thread::spawn(move || Self::pump(stderr, stderr_sender, OperationEvent::Stderr));
        loop {
            if cancel.is_cancelled() {
                match child.kill() {
                    Ok(()) => {}
                    // `EPERM`: the child is a setuid-root `sudo`, so this unprivileged process
                    // cannot signal it. Waiting would hang the caller until a password prompt
                    // it can never answer times out, so the operation is reported as cancelled
                    // (the SIGTERM convention, `-15`) and the pipes are abandoned here.
                    Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                        return Ok(-15);
                    }
                    // Already-dead children and other races are ignored: the loop keeps
                    // polling until the pumps see EOF.
                    Err(_) => {}
                }
            }
            match receiver.recv_timeout(CANCEL_POLL) {
                Ok(event) => on_event(event),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        child.wait().map(Self::exit_code)
    }
}

/// Sensitive stdin buffer that zeroes its bytes when dropped (without `unsafe`).
struct ZeroizingBytes(Vec<u8>);

impl Drop for ZeroizingBytes {
    fn drop(&mut self) {
        self.0.fill(0);
        self.0.clear();
    }
}

impl CommandRunning for ProcessCommandRunner {
    fn run_streaming(
        &self,
        command: &PlannedCommand,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(OperationEvent),
    ) {
        self.run_streaming_with_stdin(command, None, cancel, on_event);
    }

    fn run_streaming_with_stdin(
        &self,
        command: &PlannedCommand,
        stdin: Option<&[u8]>,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(OperationEvent),
    ) {
        on_event(OperationEvent::Started);

        let Some(executable) = command.argv.first().filter(|exe| !exe.is_empty()) else {
            on_event(OperationEvent::Failed("comando vacío".to_owned()));
            return;
        };
        let executable = executable.as_str();
        if !self.allow_shell && Self::is_shell(executable) {
            on_event(OperationEvent::Failed(
                "rechazado: el ejecutor directo no corre un shell".to_owned(),
            ));
            return;
        }
        if !Self::is_launchable(executable) {
            on_event(OperationEvent::Failed(format!(
                "no se puede ejecutar {executable}"
            )));
            return;
        }
        if cancel.is_cancelled() {
            on_event(OperationEvent::Failed("cancelado".to_owned()));
            return;
        }

        let mut builder = Command::new(executable);
        builder.args(&command.argv[1..]);
        builder.env("PATH", Self::merged_environment_path());
        builder.envs(&command.environment);
        if let Some(directory) = command.working_directory.as_deref() {
            // A missing cwd is a failure, never a silent fallback: `Command` would otherwise
            // run the child in this process' directory.
            if !Self::ensure_working_directory(directory) {
                on_event(OperationEvent::Failed(format!(
                    "no se puede usar el directorio de trabajo {directory}"
                )));
                return;
            }
            builder.current_dir(directory);
        }
        let secret_stdin = stdin.map(|bytes| ZeroizingBytes(bytes.to_vec()));
        if secret_stdin.is_some() {
            builder.stdin(Stdio::piped());
        } else {
            builder.stdin(Stdio::null());
        }
        builder.stderr(Stdio::piped());

        // A PTY keeps progress bars live; when openpty fails we degrade to a plain pipe.
        let (master, slave) = command
            .allocate_pty
            .then(|| {
                openpty(
                    &Winsize {
                        ws_row: 40,
                        ws_col: 100,
                        ws_xpixel: 0,
                        ws_ypixel: 0,
                    },
                    None,
                )
                .ok()
            })
            .flatten()
            .map(|owned| {
                (
                    Some(File::from(owned.master)),
                    Some(File::from(owned.slave)),
                )
            })
            .unwrap_or((None, None));
        // `Stdio::from` takes the slave File; spawn closes the parent copy, so the master
        // sees EIO/EOF as soon as the child exits.
        if let Some(slave) = slave {
            builder.stdout(Stdio::from(slave));
        } else {
            builder.stdout(Stdio::piped());
        }

        let mut child = match builder.spawn() {
            Ok(child) => child,
            Err(error) => {
                on_event(OperationEvent::Failed(error.to_string()));
                return;
            }
        };
        // `spawn` borrows the builder, so it still owns the PTY slave fd. Dropping it here
        // closes the parent's copy (as Swift does right after `process.run()`); otherwise
        // the master read never sees EOF/EIO once the child exits.
        drop(builder);
        if let (Some(mut child_stdin), Some(payload)) = (child.stdin.take(), secret_stdin) {
            let _ = std::thread::spawn(move || {
                let _ = child_stdin.write_all(&payload.0);
                let _ = child_stdin.flush();
                drop(child_stdin);
                drop(payload);
            });
        }
        let stdout: Box<dyn Read + Send> = match master {
            Some(file) => Box::new(file),
            None => Box::new(child.stdout.take().expect("stdout was piped")),
        };
        let stderr = Box::new(child.stderr.take().expect("stderr was piped"));

        match self.supervise(child, stdout, stderr, cancel, on_event) {
            Ok(code) => on_event(OperationEvent::Finished(code)),
            Err(error) => on_event(OperationEvent::Failed(error.to_string())),
        }
    }
}
/// Swift decodes chunks as UTF-8 and falls back to Latin-1; mirror that instead of
/// replacing invalid bytes with U+FFFD.
fn decode_chunk(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&byte| byte as char).collect(),
    }
}
