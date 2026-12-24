//! Package caches, one unit for each language.

use reclaim_core::{Disk, Finding, Kind, Part, Rank, Unit, text};

use crate::language::{LANGUAGES, find_build_output, signs};

pub(crate) struct PackageCaches;

impl Kind for PackageCaches {
    fn name(&self) -> &'static str {
        "Package caches"
    }

    fn looks_for(&self) -> Vec<&'static str> {
        signs()
    }

    /// Also claims all build output. Where that is inside a project, the project claims it too, and
    /// comes first. So only build output outside a project stays here.
    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let mut build_output = find_build_output(disk);
        build_output.dedup_by(|inner, outer| inner.0.starts_with(&outer.0));

        let unit = |language: &crate::language::Language| {
            let caches = language.caches.iter().map(|cache| Part {
                key: format!("cache:{}", cache.tool),
                name: format!("{} cache", cache.tool),
                rank: Rank::Cache,
                paths: cache.folders(disk.home()),
                finding: Some(Finding::GrowsBack),
            });
            let build_output = build_output.iter().filter(|(_, name)| *name == language.name).map(|(folder, _)| Part {
                key: format!("build:{}", text(folder)),
                name: "Build output outside a project".to_owned(),
                rank: Rank::LooseBuildOutput,
                paths: vec![folder.clone()],
                finding: Some(Finding::GrowsBack),
            });
            Unit {
                key: language.name.to_owned(),
                name: language.name.to_owned(),
                place: None,
                parts: caches.chain(build_output).collect(),
            }
        };
        LANGUAGES.iter().map(unit).collect()
    }
}
