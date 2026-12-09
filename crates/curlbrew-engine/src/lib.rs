//! Curlbrew's NDJSON engine: a thin, stateful adapter over `curlbrew-core` and
//! `curlbrew-providers` for the TypeScript CLI.
//!
//! The CLI never sends raw shell strings or arbitrary `argv`. It asks for a `plan`, shows the
//! verbatim commands to the user, and on confirmation sends the semantic action plus the
//! expected command lines. [`server::EngineServer`] re-plans the action server-side, compares
//! every `display()` against the expectation and only then runs it through
//! [`curlbrew_core::ProcessCommandRunner`] or the catalog-backed
//! [`curlbrew_providers::AllowlistedShellRunner`].

#![forbid(unsafe_code)]

pub mod protocol;
pub mod server;
