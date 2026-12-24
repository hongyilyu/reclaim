//! Scans fixtures with the real kinds.
#![expect(clippy::unwrap_used, reason = "a failed step must stop the test")]

mod application;
mod applications;
mod copies;
mod fixture;
mod git;
mod languages;
mod submodules;
