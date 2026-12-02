//! Package sorting, filtering and numeric version comparison.
//!
//! Stubbed contract; full implementation and tests owned by Lane 1 (`lane-core`).

use crate::models::{InstalledPackage, PackageKind, PackageUpgrade};
use std::cmp::Ordering;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PackageSort {
    UpdatesFirst,
    Name,
    Version,
}

impl PackageSort {
    pub const ALL: [Self; 3] = [Self::UpdatesFirst, Self::Name, Self::Version];

    pub fn title(self) -> &'static str {
        match self {
            Self::UpdatesFirst => "Actualizaciones primero",
            Self::Name => "Nombre",
            Self::Version => "Versión",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PackageKindFilter {
    All,
    Only(PackageKind),
}

pub struct PackageOrdering;

impl PackageOrdering {
    pub fn arrange(
        packages: &[InstalledPackage],
        _query: &str,
        _upgrades_by_id: &HashMap<String, PackageUpgrade>,
        _upgrades_only: bool,
        _kind: PackageKindFilter,
        _sort: PackageSort,
    ) -> Vec<InstalledPackage> {
        packages.to_vec()
    }

    pub fn kinds(packages: &[InstalledPackage]) -> Vec<PackageKind> {
        PackageKind::ALL
            .into_iter()
            .filter(|kind| packages.iter().any(|p| p.kind == *kind))
            .collect()
    }
}

pub struct VersionText;

impl VersionText {
    pub fn compare(left: &str, right: &str) -> Ordering {
        left.cmp(right)
    }
}
