//! The kinds of unit reclaim knows. Each is one file here and one entry in [`ALL`].

pub mod applications;
mod caches;
mod git;
mod language;

use reclaim_core::Kind;

/// Every kind, in the order their units are listed when they are the same size.
pub const ALL: &[&dyn Kind] = &[
    &caches::PackageCaches, //
    &git::GitProjects,
    applications::HERE,
];
