//! Shared plumbing for the native Linux providers (`apt`, `dnf`, `pacman`, `flatpak`).
//!
//! Everything here is pure argv construction and output parsing: no provider reaches a shell,
//! every read runs under the C locale so the parsers see one stable format, and every mutation
//! goes through [`Elevation`], which owns the `sudo -n` rule.

use crate::support::{ToolCommand, sort_case_insensitive};
use curlbrew_core::{
    InstalledPackage, Locating, PackageKind, PackageName, PlannedCommand, ProviderId, VersionText,
};
use std::collections::BTreeMap;

/// Environment for every read command.
///
/// `LC_ALL=C` / `LANG=C` pin the output format: `apt list`, `dnf check-update` and `pacman`
/// translate column headers and messages, which would break the parsers (and make a scan depend
/// on the desktop language).
pub fn c_locale_env() -> BTreeMap<String, String> {
    [("LC_ALL", "C"), ("LANG", "C")]
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

/// Read-only command under the C locale, without a PTY.
pub fn read_command(
    binary: impl Into<String>,
    arguments: &[&str],
    summary: impl Into<String>,
) -> PlannedCommand {
    ToolCommand::build(binary, arguments, summary, c_locale_env(), false)
}

/// The `sudo -n` rule shared by `apt`, `dnf` and `pacman`.
///
/// As root the tool is called directly, so a root session does not need `sudo` installed. As a
/// normal user the command is prefixed with `sudo -n`, which fails immediately instead of
/// blocking a headless engine thread on a password prompt.
pub struct Elevation;

impl Elevation {
    /// `[sudo -n] <tool> <args…>`, or `None` when the tool (or `sudo`) cannot be located.
    pub fn argv<L: Locating + ?Sized>(
        locator: &L,
        is_root: bool,
        tool: &str,
        arguments: &[&str],
    ) -> Option<Vec<String>> {
        let binary = locator.locate(tool)?;
        let mut argv = Vec::with_capacity(arguments.len() + 3);
        if !is_root {
            argv.push(locator.locate("sudo")?);
            argv.push("-n".to_owned());
        }
        argv.push(binary);
        argv.extend(arguments.iter().map(|argument| (*argument).to_owned()));
        Some(argv)
    }

    /// PTY-backed plan for an elevated command.
    ///
    /// The PTY keeps the transaction's progress readable in the log while `-n` guarantees the
    /// child never waits for a password: a missing credential surfaces as a fast failure.
    pub fn plan<L: Locating + ?Sized>(
        locator: &L,
        is_root: bool,
        tool: &str,
        arguments: &[&str],
        summary: impl Into<String>,
    ) -> Option<PlannedCommand> {
        let argv = Self::argv(locator, is_root, tool, arguments)?;
        Some(ToolCommand::from_argv(argv, summary, BTreeMap::new(), true))
    }
}

/// One `(name, version, summary)` row read from a package listing.
pub type PackageRow = (String, String, String);

/// Collapses rows that share a name, keeping the highest version, then sorts by name.
///
/// A `dpkg` database and a `dnf` system both hold several versions of the same package
/// (`kernel-core`, a half-upgraded library); the inventory shows one row, and the newest
/// installed version is the one a user expects to read.
pub fn collapse_rows(rows: Vec<PackageRow>) -> Vec<PackageRow> {
    let mut collapsed: Vec<PackageRow> = Vec::with_capacity(rows.len());
    let mut positions: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for row in rows {
        match positions.get(&row.0) {
            Some(position) => {
                let existing = &mut collapsed[*position];
                if VersionText::compare(&row.1, &existing.1) == std::cmp::Ordering::Greater {
                    existing.1 = row.1;
                }
                if existing.2.is_empty() {
                    existing.2 = row.2;
                }
            }
            None => {
                positions.insert(row.0.clone(), collapsed.len());
                collapsed.push(row);
            }
        }
    }
    collapsed.sort_by(|left, right| {
        left.0
            .to_lowercase()
            .cmp(&right.0.to_lowercase())
            .then_with(|| left.0.cmp(&right.0))
    });
    collapsed
}

/// Maps collapsed rows onto inventory packages of one kind.
pub fn installed_packages(
    rows: Vec<PackageRow>,
    provider: &ProviderId,
    kind: PackageKind,
) -> Vec<InstalledPackage> {
    let mut packages: Vec<InstalledPackage> = collapse_rows(rows)
        .into_iter()
        .map(|(name, version, summary)| {
            InstalledPackage::new(name, version, provider.clone(), kind).with_summary(summary)
        })
        .collect();
    // Rows are already name-sorted; this re-asserts the shared case-insensitive contract.
    sort_case_insensitive(&mut packages);
    packages
}

/// `name` when it passes [`PackageName::is_valid`], so no listing can turn into an argv flag.
///
/// Distribution listings qualify names with an architecture (`libc6:i386`, `bash.x86_64`); the
/// raw token is validated as-is, so a qualified name is skipped instead of being rewritten into
/// the allowlist (`:` is deliberately not accepted).
pub fn valid_name(name: &str) -> Option<&str> {
    let name = name.trim();
    PackageName::is_valid(name).then_some(name)
}

/// Drops the trailing `.<arch>` that `dnf`/`rpm` append (`bash.x86_64` → `bash`).
///
/// Only the last dotted segment is removed, so names that legitimately contain dots
/// (`python3.11`) survive.
pub fn strip_architecture(name: &str) -> &str {
    match name.rfind('.') {
        Some(index) if index > 0 => &name[..index],
        _ => name,
    }
}

/// A dependency spec reduced to a bare package name (`libc6 (>= 2.34)` → `libc6`).
pub fn dependency_name(spec: &str) -> Option<String> {
    let first = spec.split('|').next()?.trim();
    let without_version = first.split('(').next()?.trim();
    let without_arch = without_version.split(':').next()?.trim();
    valid_name(without_arch).map(ToOwned::to_owned)
}

/// `Some(url)` only for `http://` and `https://`: the UI opens this value, so `file:` or
/// `javascript:` never reaches it.
pub fn web_url(value: &str) -> Option<String> {
    let value = value.trim();
    (value.starts_with("http://") || value.starts_with("https://")).then(|| value.to_owned())
}

/// `key: value` pairs from the indented blocks `pacman -Qi`, `rpm -qi` and `apt-cache show`
/// print.
///
/// A field key starts with an uppercase letter and holds no punctuation beyond spaces and
/// dashes; anything else — an indented description line, a wrapped dependency list — continues
/// the previous value that was actually requested, and an unrequested field ends the run instead
/// of absorbing the lines below it.
pub fn key_values(text: &str, keys: &[&str]) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            current = None;
            continue;
        }
        if let Some((key, value)) = trimmed.split_once(':') {
            let key = key.trim();
            if is_field_key(key) {
                if keys.contains(&key) {
                    values.insert(key.to_owned(), value.trim().to_owned());
                    current = Some(key.to_owned());
                } else {
                    current = None;
                }
                continue;
            }
        }
        if let Some(key) = &current
            && let Some(existing) = values.get_mut(key)
        {
            if !existing.is_empty() {
                existing.push(' ');
            }
            existing.push_str(trimmed);
        }
    }
    values
}

/// `true` for `Description`, `URL`, `Depends On`, `Description-en`… and not for prose.
fn is_field_key(key: &str) -> bool {
    key.chars()
        .next()
        .is_some_and(|first| first.is_ascii_uppercase())
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '-')
}
