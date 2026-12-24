//! Package caches, one unit for each language.

use reclaim_core::{Disk, Finding, Kind, Noun, Part, Rank, Unit, Words};

use crate::language::{LANGUAGES, Language};

pub(crate) struct PackageCaches;

impl Kind for PackageCaches {
    fn name(&self) -> &'static str {
        "Package caches"
    }

    fn words(&self) -> Words {
        Words {
            unit: Noun::new("language", "languages"),
            share_of: "Of cache",
            suggested: None,
            your_call: "Only you know if you still need this.",
            grows_back: "Can be cleared",
            grows_back_when: "Comes back with your next install.",
        }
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
                    what: Noun::new("cache", "caches"),
                    evidence: None,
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
