//! Direct OS process runner with optional PTY allocation and shell rejection.
//!
//! Stubbed contract; full implementation and tests owned by Lane 1 (`lane-core`).

use crate::command::{CancelToken, CommandRunning, OperationEvent, PlannedCommand};

#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessCommandRunner {
    /// Direct runner refuses shells. `AllowlistedShellRunner` opts in after matching the catalog.
    pub allow_shell: bool,
}

impl ProcessCommandRunner {
    pub fn new(allow_shell: bool) -> Self {
        Self { allow_shell }
    }
}

impl CommandRunning for ProcessCommandRunner {
    fn run_streaming(
        &self,
        _command: &PlannedCommand,
        _cancel: &CancelToken,
        on_event: &mut dyn FnMut(OperationEvent),
    ) {
        on_event(OperationEvent::Started);
        on_event(OperationEvent::Failed(
            "ProcessCommandRunner stub (implemented in Lane 1)".to_owned(),
        ));
    }
}
