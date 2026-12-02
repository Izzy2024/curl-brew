//! Binary location contract ([`Locating`], [`StaticLocator`]) and [`BinaryLocator`].
//!
//! Full implementation + tests owned by Lane 1 (`lane-core`).

use std::collections::HashMap;
use std::path::Path;

pub trait Locating: Send + Sync {
    fn locate(&self, name: &str) -> Option<String>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BinaryLocator {
    pub search_paths: Vec<String>,
}

impl BinaryLocator {
    pub fn new(search_paths: Vec<String>) -> Self {
        Self { search_paths }
    }

    pub fn extra_paths(home: &str) -> Vec<String> {
        vec![
            "/opt/homebrew/bin".to_owned(),
            "/opt/homebrew/sbin".to_owned(),
            "/usr/local/bin".to_owned(),
            "/usr/bin".to_owned(),
            "/bin".to_owned(),
            format!("{home}/.local/bin"),
            format!("{home}/.bun/bin"),
            format!("{home}/Library/pnpm"),
            format!("{home}/Library/pnpm/bin"),
            format!("{home}/.cargo/bin"),
            format!("{home}/.deno/bin"),
            format!("{home}/.volta/bin"),
            format!("{home}/.nix-profile/bin"),
        ]
    }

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

    pub fn from_environment() -> Self {
        let path = std::env::var("PATH").unwrap_or_default();
        let home = std::env::var("HOME").unwrap_or_default();
        Self::new(Self::merged_search_paths(&path, &home))
    }
}

impl Locating for BinaryLocator {
    fn locate(&self, _name: &str) -> Option<String> {
        // Implemented in Lane 1 (`lane-core`).
        None
    }
}

#[derive(Debug, Clone, Default)]
pub struct StaticLocator {
    pub paths: HashMap<String, String>,
}

impl StaticLocator {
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
