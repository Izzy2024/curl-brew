//! Binary location contract ([`Locating`], [`StaticLocator`]) and [`BinaryLocator`].
//!
//! Ported 1:1 from `Sources/CellarCore/BinaryLocator.swift`.

use std::collections::HashMap;
use std::path::Path;

/// Resolves a bare command name to an absolute executable path.
pub trait Locating: Send + Sync {
    /// Returns the resolved path for `name`, or `None` when no executable is found.
    fn locate(&self, name: &str) -> Option<String>;
}

/// Searches a fixed list of directories for executables.
///
/// Paths that already contain a separator are validated in place instead of searched.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BinaryLocator {
    /// Directories scanned in order when resolving bare command names.
    pub search_paths: Vec<String>,
}

impl BinaryLocator {
    /// Creates a locator that scans `search_paths` in order.
    pub fn new(search_paths: Vec<String>) -> Self {
        Self { search_paths }
    }

    /// Directories that package managers commonly live in but that a minimal login shell may
    /// leave out of `PATH` (Homebrew, Linuxbrew, the native Linux distribution managers, pnpm,
    /// cargo, deno, volta, nix…).
    pub fn extra_paths(home: &str) -> Vec<String> {
        vec![
            "/opt/homebrew/bin".to_owned(),
            "/opt/homebrew/sbin".to_owned(),
            "/usr/local/bin".to_owned(),
            "/usr/bin".to_owned(),
            "/bin".to_owned(),
            // Linux: Homebrew's alternate prefix, the sbin directories where the distribution
            // package managers live, and pnpm's XDG store.
            "/home/linuxbrew/.linuxbrew/bin".to_owned(),
            "/home/linuxbrew/.linuxbrew/sbin".to_owned(),
            "/usr/local/sbin".to_owned(),
            "/usr/sbin".to_owned(),
            "/sbin".to_owned(),
            format!("{home}/.local/bin"),
            format!("{home}/.local/share/pnpm"),
            format!("{home}/.bun/bin"),
            format!("{home}/Library/pnpm"),
            format!("{home}/Library/pnpm/bin"),
            format!("{home}/.cargo/bin"),
            format!("{home}/.deno/bin"),
            format!("{home}/.volta/bin"),
            format!("{home}/.nix-profile/bin"),
        ]
    }

    /// Drops empty and relative entries from a `PATH`-style string and appends
    /// [`extra_paths`](Self::extra_paths) without duplicates, so a relative or malicious
    /// `PATH` entry can never shadow the tool directories we trust.
    pub fn merged_search_paths(path: &str, home: &str) -> Vec<String> {
        let mut parts: Vec<String> = path
            .split(':')
            .filter(|p| p.starts_with('/'))
            .map(ToOwned::to_owned)
            .collect();
        for extra in Self::extra_paths(home) {
            if !parts.contains(&extra) {
                parts.push(extra);
            }
        }
        parts
    }

    /// Builds a locator from this process' `PATH` and `HOME`.
    pub fn from_environment() -> Self {
        let path = std::env::var("PATH").unwrap_or_default();
        let home = std::env::var("HOME").unwrap_or_default();
        Self::new(Self::merged_search_paths(&path, &home))
    }

    /// True when `path` exists, is not a directory and has at least one execute bit.
    fn is_regular_executable(path: &Path) -> bool {
        match std::fs::metadata(path) {
            Ok(metadata) => {
                use std::os::unix::fs::PermissionsExt;
                !metadata.is_dir() && metadata.permissions().mode() & 0o111 != 0
            }
            Err(_) => false,
        }
    }
}

impl Locating for BinaryLocator {
    fn locate(&self, name: &str) -> Option<String> {
        if name.contains('/') {
            return Self::is_regular_executable(Path::new(name)).then(|| name.to_owned());
        }
        self.search_paths.iter().find_map(|directory| {
            let candidate = Path::new(directory).join(name);
            Self::is_regular_executable(&candidate)
                .then(|| candidate.to_string_lossy().into_owned())
        })
    }
}

/// Fixed lookup table used by tests and scripted runs.
#[derive(Debug, Clone, Default)]
pub struct StaticLocator {
    /// Maps command names to absolute paths.
    pub paths: HashMap<String, String>,
}

impl StaticLocator {
    /// Creates a locator that answers only from `paths`.
    pub fn new(paths: HashMap<String, String>) -> Self {
        Self { paths }
    }
}

impl Locating for StaticLocator {
    fn locate(&self, name: &str) -> Option<String> {
        if let Some(found) = self.paths.get(name) {
            return Some(found.clone());
        }
        let base = Path::new(name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(name);
        self.paths.get(base).cloned()
    }
}
