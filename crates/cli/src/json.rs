use std::cmp::Reverse;

use reclaim_core::{Finding, FoundUnit, Freed, Scan, text};
use serde_json::{Value, json};

use crate::key;

pub(crate) fn of(scan: &Scan, selection: Option<Freed>) -> Value {
    let sizes = scan.sizes();
    let unit = |found: &FoundUnit| {
        let holders: Vec<_> = found.holders().collect();
        let parts = found.unit.parts.iter().zip(&holders).map(|(part, holder)| {
            json!({
                "key": key(&found.unit.key, &part.key),
                "name": part.name,
                "paths": part.paths.iter().map(|path| text(path)).collect::<Vec<_>>(),
                "size": sizes[*holder],
                "frees": freed(scan.frees(&[*holder])),
                "finding": part.finding.as_ref().map(finding),
            })
        });
        json!({
            "kind": found.kind,
            "key": found.unit.key,
            "name": found.unit.name,
            "place": found.unit.place.as_deref().map(text),
            "size": sizes[found.holders()].iter().sum::<u64>(),
            "frees": freed(scan.frees(&holders)),
            "parts": parts.collect::<Vec<_>>(),
        })
    };
    let mut units: Vec<_> = scan.units.iter().collect();
    units.sort_by_key(|found| Reverse(sizes[found.holders()].iter().sum::<u64>()));

    let parts = sizes.len() - scan.large_files.len();
    let large_files = scan.large_files.iter().zip(&sizes[parts..]);
    json!({
        "root": text(&scan.root),
        "is_whole_disk": scan.is_whole_disk,
        "disk": { "size": scan.space.size, "free": scan.space.free },
        "units": units.into_iter().map(unit).collect::<Vec<_>>(),
        "large_files": large_files.map(|(path, size)| json!({ "path": text(path), "size": size })).collect::<Vec<_>>(),
        "everything_else": scan.everything_else(),
        "remainder": scan.remainder(),
        "selection": selection.map(freed),
        "unreadable": scan.unreadable.iter()
            .map(|folder| json!({ "path": text(&folder.path), "reason": folder.reason }))
            .collect::<Vec<_>>(),
        "warnings": scan.warnings.iter()
            .map(|warning| json!({ "path": warning.path.as_deref().map(text), "message": warning.message }))
            .collect::<Vec<_>>(),
    })
}

fn freed(freed: Freed) -> Value {
    json!({ "at_least": freed.at_least, "at_most": freed.at_most })
}

fn finding(finding: &Finding) -> Value {
    match finding {
        Finding::Suggested(reasons) => json!({ "suggested": reasons }),
        Finding::YourCall(reasons) => json!({ "your_call": reasons }),
        Finding::GrowsBack => json!("grows_back"),
    }
}
