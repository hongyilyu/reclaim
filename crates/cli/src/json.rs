use std::{cmp::Reverse, time::SystemTime};

use reclaim_core::{Finding, FoundUnit, Freed, LargeFile, LargeFolder, Scan, Warning, text};
use serde_json::{Value, json};

use crate::{LARGE_FOLDERS, key, part_key};

pub(crate) fn of(scan: &Scan, selection: Option<Freed>) -> Value {
    let sizes = scan.sizes();
    let unit = |found: &FoundUnit| {
        let parts = found.unit.parts.iter().zip(found.holders()).map(|(part, holder)| {
            json!({
                "key": part_key(&found.kind, &found.unit.key, &part.key),
                "name": part.name,
                "what": part.what.one,
                "evidence": part.evidence,
                "paths": part.paths.iter().map(|path| text(path)).collect::<Vec<_>>(),
                "size": sizes[holder],
                "frees": freed(scan.frees(&[holder])),
                "last_used": part.last_used.map(seconds),
                "finding": part.finding.as_ref().map(finding),
            })
        });
        json!({
            "kind": found.kind,
            "key": key(&found.kind, &found.unit.key),
            "name": found.unit.name,
            "place": found.unit.place.as_deref().map(text),
            "size": found.size(&sizes),
            "frees": freed(scan.frees(&found.holders().collect::<Vec<_>>())),
            "parts": parts.collect::<Vec<_>>(),
        })
    };
    let large_folder = |folder: &LargeFolder| {
        let units = folder.units_inside.iter().map(|unit| &scan.units[*unit]);
        json!({
            "key": key(LARGE_FOLDERS, &folder.key),
            "path": text(&folder.path),
            "size": sizes[folder.holder],
            "frees": freed(scan.frees(&[folder.holder])),
            "units_inside": units.map(|found| key(&found.kind, &found.unit.key)).collect::<Vec<_>>(),
        })
    };
    let large_file = |file: &LargeFile| json!({ "path": text(&file.path), "size": sizes[file.holder] });
    let warning = |warning: &Warning| json!({ "path": warning.path.as_deref().map(text), "message": warning.message });

    let mut units: Vec<_> = scan.units.iter().collect();
    units.sort_by_key(|found| Reverse(found.size(&sizes)));
    let mut large_folders: Vec<_> = scan.large_folders.iter().collect();
    large_folders.sort_by_key(|folder| Reverse(sizes[folder.holder]));

    json!({
        "root": text(&scan.root),
        "is_whole_disk": scan.is_whole_disk,
        "disk": { "size": scan.space.size, "free": scan.space.free },
        "units": units.into_iter().map(unit).collect::<Vec<_>>(),
        "large_folders": large_folders.into_iter().map(large_folder).collect::<Vec<_>>(),
        "large_files": scan.large_files_by_size(&sizes).into_iter().map(large_file).collect::<Vec<_>>(),
        "everything_else": scan.everything_else(),
        "remainder": scan.remainder(),
        "excess": scan.excess(),
        "selection": selection.map(freed),
        "unreadable": scan.unreadable.iter()
            .map(|folder| json!({ "path": text(&folder.path), "reason": folder.reason }))
            .collect::<Vec<_>>(),
        "unasked": { "files": scan.unasked.files, "size": scan.unasked.bytes },
        "warnings": scan.warnings.iter().map(warning).collect::<Vec<_>>(),
    })
}

fn freed(freed: Freed) -> Value {
    json!({ "at_least": freed.at_least, "at_most": freed.at_most })
}

/// Seconds since 1970, and before that less than nothing.
fn seconds(time: SystemTime) -> i64 {
    let whole = |seconds: u64| i64::try_from(seconds).unwrap_or(i64::MAX);
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => whole(after.as_secs()),
        Err(before) => -whole(before.duration().as_secs()),
    }
}

fn finding(finding: &Finding) -> Value {
    match finding {
        Finding::Suggested(reasons) => json!({ "suggested": reasons }),
        Finding::YourCall(reasons) => json!({ "your_call": reasons }),
        Finding::GrowsBack => json!("grows_back"),
    }
}
