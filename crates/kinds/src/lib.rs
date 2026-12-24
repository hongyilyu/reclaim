//! The kinds of unit reclaim knows. Each is one file here and one entry in [`ALL`].

pub mod applications;
mod caches;
mod git;
mod language;

use reclaim_core::Kind;

/// Every kind. The app goes by the place of a kind here for its color and its place on the ring, so a new one goes to the
/// end.
pub const ALL: &[&dyn Kind] = &[
    &caches::PackageCaches, //
    &git::GitProjects,
    applications::HERE,
];
