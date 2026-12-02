//! Download progress model and terminal output parser.
//!
//! Stubbed contract; full implementation (port of `DownloadProgress.swift`) and tests owned by
//! Lane 1 (`lane-core`).

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DownloadProgress {
    pub label: String,
    pub fraction: Option<f64>,
    pub transferred_text: Option<String>,
    pub remaining_text: Option<String>,
    pub percent_text: Option<String>,
    pub cli_bar_line: String,
    pub is_finished: bool,
}

impl DownloadProgress {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            ..Self::default()
        }
    }
}

pub struct ProgressParser;

impl ProgressParser {
    pub fn strip_terminal_sequences(text: &str) -> String {
        text.to_owned()
    }

    pub fn split_segments(text: &str) -> Vec<String> {
        text.lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect()
    }

    pub fn parse(_segment: &str) -> Option<DownloadProgress> {
        None
    }

    pub fn is_non_error_stderr(_segment: &str) -> bool {
        false
    }
}
