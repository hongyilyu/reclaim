//! Package caches, one unit for each language.

use reclaim_core::{Disk, Finding, Kind, Part, Rank, Unit};

use crate::language::{LANGUAGES, Language, TOOL_SIGNS, find_tool_folders};

pub(crate) struct PackageCaches;

impl Kind for PackageCaches {
    fn name(&self) -> &'static str {
        "Package caches"
    }

    fn looks_for(&self) -> Vec<&'static str> {
        TOOL_SIGNS.to_vec()
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        find_tool_folders(disk).for_each(|folder| disk.keep_whole(folder));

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
                    finding: Some(Finding::GrowsBack),
                })
                .collect(),
        };
        LANGUAGES.iter().map(unit).collect()
    }
}
