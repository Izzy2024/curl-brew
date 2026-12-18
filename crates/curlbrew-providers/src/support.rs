//! Shared plumbing for the package-manager providers.
//!
//! Ports `Sources/CellarProviders/Support.swift`: command construction ([`ToolCommand`]), output
//! validation ([`CommandText`], [`CommandJSON`]), the availability probe ([`ProviderProbe`]) and
//! the on-disk JavaScript layouts ([`JSPaths`]).

use curlbrew_core::{
    CommandDefaults, CommandResult, CommandRunning, InstalledPackage, Locating, PackageDetails,
    PlannedCommand, ProviderAvailability, ProviderFailure, ProviderId,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Builds the [`PlannedCommand`] for a package-manager invocation.
///
/// Every provider command runs in [`CommandDefaults::isolated_directory`] so a tool that walks
/// upward looking for `package.json` or `.npmrc` cannot reach the user's project.
pub struct ToolCommand;

impl ToolCommand {
    /// Command with no extra environment and no PTY.
    pub fn make(
        binary: impl Into<String>,
        arguments: &[&str],
        summary: impl Into<String>,
    ) -> PlannedCommand {
        Self::build(binary, arguments, summary, BTreeMap::new(), false)
    }

    /// Command with an explicit environment and PTY preference.
    pub fn build(
        binary: impl Into<String>,
        arguments: &[&str],
        summary: impl Into<String>,
        environment: BTreeMap<String, String>,
        allocate_pty: bool,
    ) -> PlannedCommand {
        let mut argv = Vec::with_capacity(arguments.len() + 1);
        argv.push(binary.into());
        argv.extend(arguments.iter().map(|argument| (*argument).to_owned()));
        Self::from_argv(argv, summary, environment, allocate_pty)
    }

    /// Command from an argv that is already assembled, e.g. one with a `sudo -n` prefix.
    pub fn from_argv(
        argv: Vec<String>,
        summary: impl Into<String>,
        environment: BTreeMap<String, String>,
        allocate_pty: bool,
    ) -> PlannedCommand {
        let mut command = PlannedCommand::new(argv, summary)
            .with_env(environment)
            .with_pty(allocate_pty);
        // No sandbox directory means no `cd`: running in an inherited directory is worse than
        // running in a directory someone else could have planted, so the runner keeps the
        // process where it started when `None` comes back.
        if let Some(directory) = CommandDefaults::isolated_directory() {
            command = command.with_working_directory(Some(directory.to_owned()));
        }
        command
    }
}

/// Text validation for commands whose only contract is "exit 0 and print something".
pub struct CommandText;

impl CommandText {
    /// Plain-text stdout, or a [`ProviderFailure`] carrying the process failure.
    pub fn stdout(
        result: &CommandResult,
        provider: &ProviderId,
    ) -> Result<String, ProviderFailure> {
        if let Some(failure) = &result.failure {
            return Err(ProviderFailure::new(provider.clone(), failure.clone()));
        }
        if result.exit_code != Some(0) {
            return Err(ProviderFailure::new(
                provider.clone(),
                Self::failure_message(result),
            ));
        }
        Ok(result.stdout.clone())
    }

    /// Visible failure text: stderr without ANSI colour, or the exit code when stderr is empty.
    pub fn failure_message(result: &CommandResult) -> String {
        let detail = Self::stripping_ansi_sequences(&result.stderr)
            .trim()
            .to_owned();
        if detail.is_empty() {
            format!(
                "el comando terminó con código {}",
                result.exit_code.unwrap_or(-1)
            )
        } else {
            detail
        }
    }

    /// Removes the CSI sequences (`ESC [` … final byte in `0x40..=0x7E`) that Homebrew colours
    /// stderr with. An incomplete sequence is kept as-is.
    pub fn stripping_ansi_sequences(text: &str) -> String {
        let scalars: Vec<char> = text.chars().collect();
        let mut output = String::with_capacity(text.len());
        let mut index = 0;
        while index < scalars.len() {
            let starts_csi = scalars[index] == '\u{1b}'
                && index + 1 < scalars.len()
                && scalars[index + 1] == '[';
            if !starts_csi {
                output.push(scalars[index]);
                index += 1;
                continue;
            }
            let mut end = index + 2;
            while end < scalars.len() && !(0x40..=0x7e).contains(&(scalars[end] as u32)) {
                end += 1;
            }
            if end < scalars.len() {
                index = end + 1;
            } else {
                output.push(scalars[index]);
                index += 1;
            }
        }
        output
    }
}

/// Validation for commands that must print a JSON document.
pub struct CommandJSON;

impl CommandJSON {
    /// JSON text from stdout, rejecting empty or invalid output unless `accept_non_zero` allows a
    /// non-zero exit code with headers only (npm and pnpm print partial JSON on failures).
    pub fn data(
        result: &CommandResult,
        provider: &ProviderId,
        accept_non_zero: bool,
    ) -> Result<String, ProviderFailure> {
        if let Some(failure) = &result.failure {
            return Err(ProviderFailure::new(provider.clone(), failure.clone()));
        }
        if result.stdout.trim().is_empty() {
            if result.exit_code == Some(0) || accept_non_zero {
                return Ok("{}".to_owned());
            }
            return Err(ProviderFailure::new(
                provider.clone(),
                CommandText::failure_message(result),
            ));
        }
        let object_or_array = matches!(
            serde_json::from_str::<Value>(&result.stdout),
            Ok(Value::Object(_) | Value::Array(_))
        );
        if !object_or_array {
            return Err(ProviderFailure::new(
                provider.clone(),
                CommandText::failure_message(result),
            ));
        }
        if !accept_non_zero && result.exit_code != Some(0) {
            return Err(ProviderFailure::new(
                provider.clone(),
                CommandText::failure_message(result),
            ));
        }
        Ok(result.stdout.clone())
    }
}

/// Asks a tool for `--version` and maps the outcome onto [`ProviderAvailability`].
pub struct ProviderProbe;

impl ProviderProbe {
    /// Checks that `binary` is locatable, then runs it with `--version`.
    pub fn availability<L, R>(
        binary: &str,
        locator: &L,
        runner: &R,
        environment: BTreeMap<String, String>,
    ) -> ProviderAvailability
    where
        L: Locating + ?Sized,
        R: CommandRunning + ?Sized,
    {
        let Some(path) = locator.locate(binary) else {
            return ProviderAvailability::Missing {
                expected_binary: binary.to_owned(),
            };
        };
        let command = ToolCommand::build(
            path.clone(),
            &["--version"],
            format!("Versión de {binary}"),
            environment,
            false,
        );
        let result = runner.collect(&command);
        if let Some(failure) = result.failure {
            return ProviderAvailability::Failed { message: failure };
        }
        if result.exit_code != Some(0) {
            return ProviderAvailability::Failed {
                message: CommandText::failure_message(&result),
            };
        }
        let version = first_line(&result.stdout);
        ProviderAvailability::Available {
            version,
            binary: path,
        }
    }
}

/// First non-empty line of `text`, trimmed. Mirrors Swift's `split` + `first` + `trimming`.
pub(crate) fn first_line(text: &str) -> String {
    text.split(['\n', '\r'])
        .find(|line| !line.is_empty())
        .map(|line| line.trim().to_owned())
        .unwrap_or_default()
}

/// Filesystem layout of globally installed JavaScript packages.
pub struct JSPaths;

impl JSPaths {
    /// `modules/<scope>/<name>` for a possibly scoped package name.
    pub fn package_directory(modules: &Path, name: &str) -> PathBuf {
        name.split('/')
            .filter(|part| !part.is_empty())
            .fold(modules.to_path_buf(), |path, part| path.join(part))
    }

    /// `version` from `<directory>/package.json`, when present and non-empty.
    pub fn version(directory: &Path) -> Option<String> {
        let object = Self::json(directory)?;
        object
            .get("version")
            .and_then(Value::as_str)
            .filter(|version| !version.is_empty())
            .map(ToOwned::to_owned)
    }

    /// Description, homepage and sorted dependencies from `<directory>/package.json`.
    pub fn details(directory: &Path) -> Option<PackageDetails> {
        let object = Self::json(directory)?;
        let mut dependencies: Vec<String> = object
            .get("dependencies")
            .and_then(Value::as_object)
            .map(|map| map.keys().cloned().collect())
            .unwrap_or_default();
        dependencies.sort();
        Some(PackageDetails {
            summary: object
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            homepage: object
                .get("homepage")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            location: Some(directory.to_string_lossy().into_owned()),
            dependencies,
            pinned: false,
        })
    }

    fn json(directory: &Path) -> Option<Value> {
        let text = std::fs::read_to_string(directory.join("package.json")).ok()?;
        let value: Value = serde_json::from_str(&text).ok()?;
        value.is_object().then_some(value)
    }
}

/// Details for a JavaScript package: read from its directory, else fall back to the inventory row.
pub(crate) fn javascript_details(package: &InstalledPackage) -> PackageDetails {
    if let Some(location) = &package.location
        && let Some(details) = JSPaths::details(Path::new(location))
    {
        return details;
    }
    PackageDetails {
        summary: package.summary.clone(),
        location: package.location.clone(),
        ..PackageDetails::default()
    }
}

/// Case-insensitive name ordering, with the raw name as a stable tie-breaker.
pub fn sort_case_insensitive(packages: &mut [InstalledPackage]) {
    packages.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.name.cmp(&right.name))
    });
}
