//! Deterministic command runner for tests.
//!
//! Ported 1:1 from `Sources/CellarCore/ScriptedRunner.swift`.

use crate::command::{CancelToken, CommandRunning, OperationEvent, PlannedCommand};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Script {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub failure: Option<String>,
}

impl Script {
    pub fn ok(stdout: impl Into<String>) -> Self {
        Self {
            stdout: stdout.into(),
            ..Self::default()
        }
    }

    pub fn with_stderr(mut self, stderr: impl Into<String>) -> Self {
        self.stderr = stderr.into();
        self
    }

    pub fn with_exit_code(mut self, code: i32) -> Self {
        self.exit_code = code;
        self
    }

    pub fn with_failure(mut self, failure: impl Into<String>) -> Self {
        self.failure = Some(failure.into());
        self
    }
}

#[derive(Debug, Default)]
pub struct ScriptedRunner {
    inner: Mutex<ScriptedInner>,
}

#[derive(Debug, Default)]
struct ScriptedInner {
    scripts: HashMap<String, Script>,
    ran: Vec<Vec<String>>,
    stdin_log: Vec<(Vec<String>, Option<Vec<u8>>)>,
}

impl ScriptedRunner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set<S: AsRef<str>>(&self, argv: &[S], script: Script) {
        let key = Self::key_str(argv);
        self.inner.lock().unwrap().scripts.insert(key, script);
    }

    pub fn ran(&self) -> Vec<Vec<String>> {
        self.inner.lock().unwrap().ran.clone()
    }

    pub fn received_stdin(&self) -> Vec<(Vec<String>, Option<Vec<u8>>)> {
        self.inner.lock().unwrap().stdin_log.clone()
    }

    fn key(argv: &[String]) -> String {
        argv.join("\0")
    }

    fn key_str<S: AsRef<str>>(argv: &[S]) -> String {
        argv.iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>()
            .join("\0")
    }

    fn basename_argv(argv: &[String]) -> Vec<String> {
        let mut copy = argv.to_vec();
        if let Some(first) = copy.first_mut()
            && let Some(base) = Path::new(first.as_str())
                .file_name()
                .and_then(|s| s.to_str())
        {
            *first = base.to_owned();
        }
        copy
    }
}

impl CommandRunning for ScriptedRunner {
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
        _cancel: &CancelToken,
        on_event: &mut dyn FnMut(OperationEvent),
    ) {
        let key = Self::key(&command.argv);
        let base_key = Self::key(&Self::basename_argv(&command.argv));
        let script = {
            let mut inner = self.inner.lock().unwrap();
            inner.ran.push(command.argv.clone());
            inner
                .stdin_log
                .push((command.argv.clone(), stdin.map(|bytes| bytes.to_vec())));
            inner
                .scripts
                .get(&key)
                .or_else(|| inner.scripts.get(&base_key))
                .cloned()
        };

        on_event(OperationEvent::Started);
        let Some(script) = script else {
            on_event(OperationEvent::Failed(format!(
                "sin guion para {}",
                command.argv.join(" ")
            )));
            return;
        };
        if let Some(failure) = script.failure {
            on_event(OperationEvent::Failed(failure));
            return;
        }
        if !script.stdout.is_empty() {
            on_event(OperationEvent::Stdout(script.stdout));
        }
        if !script.stderr.is_empty() {
            on_event(OperationEvent::Stderr(script.stderr));
        }
        on_event(OperationEvent::Finished(script.exit_code));
    }
}
