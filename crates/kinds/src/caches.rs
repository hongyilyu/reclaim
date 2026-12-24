//! Package caches, one unit for each language.

use reclaim_core::{Disk, Finding, Kind, Part, Rank, Unit};

use crate::language::{LANGUAGES, Language};

pub(crate) struct PackageCaches;

impl Kind for PackageCaches {
    fn name(&self) -> &'static str {
        "Package caches"
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let unit = |language: &Language| Unit {
            key: language.name.to_owned(),
            name: language.name.to_owned(),
            place: None,
            parts: language
                .caches
                .iter()
                .map(|cache| Part {
                    key: format!("cache:{}", cache.tool),
                    name: format!("{} cache", cache.tool),
                    rank: Rank::Cache,
                    paths: cache.folders(disk.home()),
                    last_used: None,
                    finding: Some(Finding::GrowsBack),
                })
                .collect(),
        };
        LANGUAGES.iter().map(unit).collect()
    }
}
