//! Package sorting, filtering and numeric version comparison.
//!
//! Ported 1:1 from `Sources/CellarCore/PackageOrdering.swift`.

use crate::models::{InstalledPackage, PackageKind, PackageUpgrade};
use std::cmp::Ordering;
use std::collections::HashMap;

/// How the installed list is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PackageSort {
    /// Updates first, then by name. The default ordering.
    UpdatesFirst,
    /// Case-insensitive by name.
    Name,
    /// Newest installed version first, to see what was just added.
    Version,
}

impl PackageSort {
    pub const ALL: [Self; 3] = [Self::UpdatesFirst, Self::Name, Self::Version];

    /// Filter title shown in the UI.
    pub fn title(self) -> &'static str {
        match self {
            Self::UpdatesFirst => "Actualizaciones primero",
            Self::Name => "Nombre",
            Self::Version => "Versión",
        }
    }
}

/// Kind filter for the installed list. [`PackageKindFilter::All`] keeps everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PackageKindFilter {
    /// No kind filter.
    All,
    /// Keep only packages of this kind.
    Only(PackageKind),
}

/// Search, update filter, kind filter and ordering for the installed list.
///
/// [`PackageSort::UpdatesFirst`] is stable: within "has update" and "no update" the packages
/// sort by name, so the list does not jump between reloads.
pub struct PackageOrdering;

impl PackageOrdering {
    /// Applies query, updates-only filter, kind filter and the requested sort.
    pub fn arrange(
        packages: &[InstalledPackage],
        query: &str,
        upgrades_by_id: &HashMap<String, PackageUpgrade>,
        upgrades_only: bool,
        kind: PackageKindFilter,
        sort: PackageSort,
    ) -> Vec<InstalledPackage> {
        let trimmed = query.trim();
        let mut filtered: Vec<InstalledPackage> = packages
            .iter()
            .filter(|package| {
                if !trimmed.is_empty() && !Self::matches(package, trimmed) {
                    return false;
                }
                if upgrades_only && !upgrades_by_id.contains_key(&package.id) {
                    return false;
                }
                if let PackageKindFilter::Only(wanted) = kind && package.kind != wanted {
                    return false;
                }
                true
            })
            .cloned()
            .collect();
        Self::sorted(&mut filtered, upgrades_by_id, sort);
        filtered
    }

    /// The search matches the name and the summary, case-insensitively.
    fn matches(package: &InstalledPackage, query: &str) -> bool {
        let lower = query.to_lowercase();
        if package.name.to_lowercase().contains(&lower) {
            return true;
        }
        !package.summary.is_empty() && package.summary.to_lowercase().contains(&lower)
    }

    /// Sorts in place with the requested strategy.
    fn sorted(
        packages: &mut [InstalledPackage],
        upgrades_by_id: &HashMap<String, PackageUpgrade>,
        sort: PackageSort,
    ) {
        match sort {
            PackageSort::UpdatesFirst => packages.sort_by(|left, right| {
                let left_has = upgrades_by_id.contains_key(&left.id);
                let right_has = upgrades_by_id.contains_key(&right.id);
                if left_has != right_has {
                    // Updates first: a package with an upgrade sorts before one without.
                    return right_has.cmp(&left_has);
                }
                Self::by_name(left, right)
            }),
            PackageSort::Name => packages.sort_by(Self::by_name),
            PackageSort::Version => packages.sort_by(|left, right| {
                let order = VersionText::compare(&left.version, &right.version);
                if order != Ordering::Equal {
                    // Newest version first.
                    return order.reverse();
                }
                Self::by_name(left, right)
            }),
        }
    }

    fn by_name(left: &InstalledPackage, right: &InstalledPackage) -> Ordering {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.name.cmp(&right.name))
    }

    /// Kinds present in the list, in the order the filters are shown.
    pub fn kinds(packages: &[InstalledPackage]) -> Vec<PackageKind> {
        PackageKind::ALL
            .into_iter()
            .filter(|kind| packages.iter().any(|p| p.kind == *kind))
            .collect()
    }
}

/// Compares versions by numeric chunks, without relying on any OS version type.
///
/// `"1.10.0"` is greater than `"1.9.2"`; chunks that are not numbers compare as text.
/// When one version is a prefix of the other, the one with more chunks wins.
pub struct VersionText;

impl VersionText {
    /// Case-insensitive, chunk-wise version comparison.
    pub fn compare(left: &str, right: &str) -> Ordering {
        let left_parts = Self::split(left);
        let right_parts = Self::split(right);
        for (a, b) in left_parts.iter().zip(right_parts.iter()) {
            match (a.parse::<u64>(), b.parse::<u64>()) {
                (Ok(x), Ok(y)) if x != y => return x.cmp(&y),
                (Ok(_), Ok(_)) => {}
                _ => {
                    let order = a.to_lowercase().cmp(&b.to_lowercase());
                    if order != Ordering::Equal {
                        return order;
                    }
                }
            }
        }
        left_parts.len().cmp(&right_parts.len())
    }

    fn split(text: &str) -> Vec<&str> {
        text.split(['.', '-', '_'])
            .filter(|part| !part.is_empty())
            .collect()
    }
}
