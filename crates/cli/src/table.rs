use std::{
    cmp::Reverse,
    fmt::{self, Write},
    time::SystemTime,
};

use reclaim_core::{Finding, FoundUnit, Freed, Holder, Part, Scan, text};

pub(crate) fn write(output: &mut String, scan: &Scan, with_parts: bool, selection: Option<Freed>) -> fmt::Result {
    let sizes = scan.sizes();
    let frees = |holders: &[Holder]| freed(scan.frees(holders));
    let mut rows = Vec::new();
    for found in &scan.units {
        let size = found.size(&sizes);
        let frees = |holders: &[Holder]| if found.can_be_cleared { frees(holders) } else { String::new() };
        let place = found.unit.place.as_deref().map(|place| format!("  {}", text(place))).unwrap_or_default();
        let name = format!("{}  {}{place}", capitalized(&found.words.unit.one), found.unit.name);
        let mut lines = row(size, &frees(&found.holders().collect::<Vec<_>>()), &name);
        if with_parts {
            for (holder, part) in found.holders().zip(&found.unit.parts) {
                lines += &part_rows(part, sizes[holder], &frees(&[holder]));
            }
        }
        rows.push((size, lines));
    }
    for folder in &scan.large_folders {
        let names: Vec<_> = folder.units_inside.iter().map(|unit| scan.units[*unit].unit.name.as_str()).collect();
        let inside = match names.as_slice() {
            [] => String::new(),
            names if names.len() <= 3 => format!("  (inside: {})", names.join(", ")),
            names => format!("  (inside: {} and {} more)", names[..3].join(", "), names.len() - 3),
        };
        let size = sizes[folder.holder];
        let name = format!("Large folder  {}{inside}", text(&folder.path));
        rows.push((size, row(size, &frees(&[folder.holder]), &name)));
    }
    for file in scan.large_files_by_size(&sizes) {
        // It can only be viewed. It can also have more names than this one, which would keep the space.
        let size = sizes[file.holder];
        rows.push((size, row(size, "", &format!("Large file  {}", text(&file.path)))));
    }
    rows.sort_by_key(|(size, _)| Reverse(*size));

    output.push_str(&format!("{:>10}  {FREES:>24}\n", "Size"));
    output.extend(rows.into_iter().map(|(_, lines)| lines));
    output.push('\n');
    output.push_str(&row(scan.everything_else(), "", "Everything else"));
    output.push_str(&row(scan.space.free, "", "Free space"));
    let remainder = if scan.is_whole_disk {
        "Couldn't be read, on another volume, or used by the file system"
    } else {
        "Outside this folder, couldn't be read, or used by the file system"
    };
    output.push_str(&row(scan.remainder(), "", remainder));
    if scan.excess() > 0 {
        let excess = format!("-{}", bytes(scan.excess()));
        writeln!(output, "{excess:>10}  {:>24}  Too much, because something was counted twice or changed", "")?;
    }
    output.push_str(&row(scan.space.size, "", "Size of the disk"));
    writeln!(output, "\n\"{FREES}\" is less than the size where something else holds the same files.")?;
    writeln!(output, "An amount after \"up to\" is rounded up.")?;
    let mut parts = scan.units.iter().flat_map(|unit| &unit.unit.parts);
    if with_parts && parts.any(|part| matches!(part.finding, Some(Finding::YourCall(_)))) {
        writeln!(output, "The lines under \"(your call)\" say why the app doesn't suggest it and what it found.")?;
        writeln!(output, "They aren't a full list of what clearing it would lose.")?;
    }
    if with_parts {
        output.push_str(&meanings(&scan.units));
    }

    if let Some(selection) = selection {
        writeln!(output, "\nClearing the selection frees {}.", freed(selection))?;
    }
    if !scan.unreadable.is_empty() {
        writeln!(output, "\nCouldn't be read:")?;
        for folder in &scan.unreadable {
            writeln!(output, "  {}  ({})", text(&folder.path), folder.reason)?;
        }
    }
    if scan.unasked.files > 0 {
        let (files, amount) = (scan.unasked.files, at_most(scan.unasked.bytes));
        writeln!(output, "\nFiles that couldn't be checked for space they share with others: {files}")?;
        writeln!(output, "They are counted in full. Up to {amount} may be counted twice, and the space that")?;
        writeln!(output, "couldn't be read may be larger than shown by up to as much.")?;
    }
    if !scan.warnings.is_empty() {
        writeln!(output, "\nWarnings:")?;
        for warning in &scan.warnings {
            let place = warning.path.as_deref().map(|path| format!("{}: ", text(path))).unwrap_or_default();
            writeln!(output, "  {place}{}", warning.message)?;
        }
    }
    Ok(())
}

const FREES: &str = "Clearing it frees";

fn row(size: u64, frees: &str, name: &str) -> String {
    format!("{:>10}  {frees:>24}  {name}\n", bytes(size))
}

fn part_rows(part: &Part, size: u64, frees: &str) -> String {
    let finding = part.finding.as_ref().map(|finding| format!("  ({})", label(finding))).unwrap_or_default();
    let used = part.last_used.map(|time| format!("  used {}", ago(time))).unwrap_or_default();
    let mut rows = row(size, frees, &format!("    {}{finding}{used}", part.title()));
    let paths = part.paths.iter().map(|path| text(path));
    let reasons = match &part.finding {
        Some(Finding::Suggested(reasons) | Finding::YourCall(reasons)) => reasons.as_slice(),
        _ => &[],
    };
    for line in paths.chain(reasons.iter().cloned()) {
        rows += &format!("{:>10}  {:>24}        {line}\n", "", "");
    }
    rows
}

fn label(finding: &Finding) -> &'static str {
    match finding {
        Finding::Suggested(_) => "suggested",
        Finding::YourCall(_) => "your call",
        Finding::GrowsBack => "grows back",
    }
}

/// What each kind means by the words in brackets, as far as they occur.
fn meanings(units: &[FoundUnit]) -> String {
    let mut lines: Vec<String> = Vec::new();
    for found in units {
        for finding in found.unit.parts.iter().filter_map(|part| part.finding.as_ref()) {
            let meaning = match finding {
                Finding::Suggested(_) => found.words.suggested.unwrap_or_default(),
                Finding::YourCall(_) => found.words.your_call,
                Finding::GrowsBack => found.words.grows_back_when,
            };
            let line = format!("{}, {}: {meaning}\n", capitalized(&found.words.unit.many), label(finding));
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
    }
    format!("\n{}", lines.concat())
}

fn capitalized(word: &str) -> String {
    let mut characters = word.chars();
    characters.next().map(|first| first.to_uppercase().chain(characters).collect()).unwrap_or_default()
}

/// How long ago something was. A clock that is wrong can put it in the future, and that counts as today.
fn ago(time: SystemTime) -> String {
    match time.elapsed().unwrap_or_default().as_secs() / (24 * 60 * 60) {
        0 => "today".to_owned(),
        1 => "yesterday".to_owned(),
        days => format!("{days} days ago"),
    }
}

fn freed(freed: Freed) -> String {
    if freed.at_least == freed.at_most {
        bytes(freed.at_least)
    } else if freed.at_least == 0 {
        format!("up to {}", at_most(freed.at_most))
    } else {
        // Rounded down, because this is a promise.
        format!("{}, up to {}", rounded(freed.at_least, |bytes, step| bytes / step), at_most(freed.at_most))
    }
}

fn bytes(bytes: u64) -> String {
    rounded(bytes, |bytes, step| (bytes + step / 2) / step)
}

/// Rounded up, because this is a limit.
fn at_most(bytes: u64) -> String {
    rounded(bytes, u64::div_ceil)
}

/// In powers of 1000, as disks are sold and as macOS shows them. Stops at GB, so the rows visibly add
/// up to the size of the disk. `round` says how many steps, which are tenths of the unit, the bytes are.
fn rounded(bytes: u64, round: impl Fn(u64, u64) -> u64) -> String {
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let tenths = |step| round(bytes, step);
    let (tenths, unit) = [(tenths(100), "kB"), (tenths(100_000), "MB")]
        .into_iter()
        .find(|(tenths, _)| *tenths < 10_000)
        .unwrap_or((tenths(100_000_000), "GB"));
    format!("{}.{} {unit}", tenths / 10, tenths % 10)
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, time::Duration};

    use reclaim_core::{
        FoundUnit, Frees, Held, LargeFile, LargeFolder, Noun, Rank, Space, Unasked, Unit, Unreadable, Warning, Words,
    };

    use super::*;

    /// 0 is a project's checkout, 1 its build output, 2 a cache, 3 a large folder, and 4 to 6 large files.
    fn scan() -> Scan {
        let part = |key: &str, rank, paths: &[&str], finding| Part {
            key: key.to_owned(),
            name: key.to_owned(),
            what: Noun::new("folder", "folders"),
            evidence: None,
            rank,
            paths: paths.iter().map(PathBuf::from).collect(),
            last_used: None,
            finding,
        };
        let unit = |kind: &str, noun, key: &str, place: Option<&str>, first, parts| FoundUnit {
            kind: kind.to_owned(),
            words: Words {
                unit: noun,
                share_of: "Of it",
                suggested: Some("Done."),
                your_call: "Think about it.",
                grows_back: "Copies",
                grows_back_when: "Made again.",
            },
            can_be_cleared: true,
            unit: Unit { key: key.to_owned(), name: key.to_owned(), place: place.map(PathBuf::from), parts },
            first,
        };
        let held = |holders: &[Holder], frees, megabytes: u64| Held {
            holders: holders.to_vec(),
            frees,
            bytes: megabytes * 1_000_000,
        };
        let project = vec![
            part("checkout", Rank::Project, &["/home/ada/app"], None),
            part("build", Rank::Project, &["/home/ada/app/a", "/home/ada/app/b"], Some(Finding::GrowsBack)),
        ];
        let cache = vec![part("cache", Rank::Cache, &["/home/ada/.npm"], Some(Finding::GrowsBack))];
        Scan {
            root: "/".into(),
            is_whole_disk: true,
            space: Space { size: 20_000_000_000, free: 5_000_000_000 },
            units: vec![
                unit("Git", Noun::new("project", "projects"), "app", Some("/home/ada/app"), 0, project),
                unit("Caches", Noun::new("language", "languages"), "Node", None, 2, cache),
            ],
            large_folders: vec![LargeFolder {
                key: "/home/ada/scratch".to_owned(),
                path: "/home/ada/scratch".into(),
                holder: 3,
                units_inside: vec![0],
            }],
            large_files: [("a-copy", 4), ("film", 5), ("video", 6)]
                .map(|(name, holder)| LargeFile { path: format!("/home/ada/{name}").into(), holder })
                .to_vec(),
            held: vec![
                held(&[0], Frees::Always, 100),
                held(&[1], Frees::Always, 200),
                held(&[1, 2], Frees::Always, 400),
                held(&[2], Frees::Always, 50),
                held(&[3], Frees::Always, 2_000),
                held(&[3], Frees::Maybe, 1_000),
                held(&[3, 4], Frees::Maybe, 1_000),
                held(&[5], Frees::Always, 1_100),
                held(&[6], Frees::Maybe, 4_900),
                held(&[], Frees::Never, 700),
            ],
            unreadable: vec![Unreadable { path: "/root".into(), reason: "permission denied".to_owned() }],
            unasked: Unasked { files: 3, bytes: 2_410_000 },
            warnings: vec![Warning { path: None, message: "Something to know".to_owned() }],
        }
    }

    #[test]
    fn the_table_is_sorted_and_says_what_is_certain() {
        let mut table = String::new();
        let scan = scan();
        write(&mut table, &scan, true, Some(scan.frees(&[1, 2]))).unwrap_or_default();
        let expected = "      Size         Clearing it frees
    4.9 GB                            Large file  /home/ada/video
    4.0 GB      2.0 GB, up to 3.0 GB  Large folder  /home/ada/scratch  (inside: app)
    1.1 GB                            Large file  /home/ada/film
  450.0 MB                   50.0 MB  Language  Node
  450.0 MB                   50.0 MB      cache  (grows back)
                                            /home/ada/.npm
  300.0 MB                  300.0 MB  Project  app  /home/ada/app
  100.0 MB                  100.0 MB      checkout
                                            /home/ada/app
  200.0 MB                  200.0 MB      build  (grows back)
                                            /home/ada/app/a
                                            /home/ada/app/b

  700.0 MB                            Everything else
    5.0 GB                            Free space
    3.6 GB                            Couldn't be read, on another volume, or used by the file system
   20.0 GB                            Size of the disk

\"Clearing it frees\" is less than the size where something else holds the same files.
An amount after \"up to\" is rounded up.

Projects, grows back: Made again.
Languages, grows back: Made again.

Clearing the selection frees 650.0 MB.

Couldn't be read:
  /root  (permission denied)

Files that couldn't be checked for space they share with others: 3
They are counted in full. Up to 2.5 MB may be counted twice, and the space that
couldn't be read may be larger than shown by up to as much.

Warnings:
  Something to know
";
        assert_eq!(table, expected, "\n{table}");
    }

    /// Applications have no actions (46).
    #[test]
    fn what_can_not_be_cleared_says_what_it_is_and_not_what_it_frees() {
        let mut scan = scan();
        scan.units[1].can_be_cleared = false;
        scan.units[1].unit.parts[0].evidence = Some("named like the tool".to_owned());
        let mut table = String::new();
        write(&mut table, &scan, true, None).unwrap_or_default();
        let expected = "
  450.0 MB                            Language  Node
  450.0 MB                                cache, named like the tool  (grows back)
";
        assert!(table.contains(expected), "{table}");
        assert!(table.contains("  300.0 MB                  300.0 MB  Project  app"), "{table}");
    }

    #[test]
    fn rows_that_add_up_to_too_much_say_so() {
        let mut scan = scan();
        scan.space.free = 10_000_000_000;
        let mut table = String::new();
        write(&mut table, &scan, false, None).unwrap_or_default();
        let expected = "   10.0 GB                            Free space
       0 B                            Couldn't be read, on another volume, or used by the file system
   -1.5 GB                            Too much, because something was counted twice or changed
   20.0 GB                            Size of the disk
";
        assert!(table.contains(expected), "{table}");
        let json = crate::json::of(&scan, None);
        assert_eq!((&json["remainder"], &json["excess"]), (&0.into(), &1_450_000_000.into()));
        assert_eq!(json["unasked"], serde_json::json!({ "files": 3, "size": 2_410_000 }));
    }

    #[test]
    fn what_is_freed_is_never_promised_by_rounding() {
        let say = |at_least, at_most| freed(Freed { at_least, at_most });
        assert_eq!(say(1_073_741_824, 1_077_936_128), "1.0 GB, up to 1.1 GB");
        assert_eq!(say(1_073_741_824, 1_073_741_824), "1.1 GB");
        assert_eq!((say(0, 1_040_187_392), say(0, 999)), ("up to 1.1 GB".to_owned(), "up to 999 B".to_owned()));
        assert_eq!(
            (say(999_999, 999_999), say(999_940_000, 999_960_000)),
            ("1.0 MB".to_owned(), "999.9 MB, up to 1.0 GB".to_owned())
        );
    }

    #[test]
    fn a_time_that_can_not_be_right_is_shown_all_the_same() {
        let day = Duration::from_secs(24 * 60 * 60);
        let now = SystemTime::now();
        assert_eq!(
            [now + 9 * day, now, now - day, now - 40 * day].map(ago),
            ["today", "today", "yesterday", "40 days ago"]
        );
        assert!(ago(SystemTime::UNIX_EPOCH - day).ends_with(" days ago"));

        let mut scan = scan();
        let mut show = |time| {
            scan.units[0].unit.parts[0].last_used = time;
            let mut table = String::new();
            write(&mut table, &scan, true, None).unwrap_or_default();
            (
                table.contains("checkout  used "),
                crate::json::of(&scan, None)["units"][1]["parts"][0]["last_used"].clone(),
            )
        };
        assert_eq!(show(None), (false, serde_json::Value::Null));
        assert_eq!(show(Some(SystemTime::UNIX_EPOCH + day)), (true, 86_400.into()));
        assert_eq!(show(Some(SystemTime::UNIX_EPOCH - day)), (true, (-86_400).into()));
    }

    #[test]
    fn a_table_with_reasons_says_that_they_are_not_everything() {
        let mut scan = scan();
        let show = |scan: &Scan, with_parts| {
            let mut table = String::new();
            write(&mut table, scan, with_parts, None).unwrap_or_default();
            table.contains("They aren't a full list of what clearing it would lose.")
        };
        assert!(!show(&scan, true));
        scan.units[0].unit.parts[0].finding = Some(Finding::YourCall(vec!["It is locked".to_owned()]));
        assert_eq!((show(&scan, true), show(&scan, false)), (true, false));
    }

    #[test]
    fn a_key_selects_a_unit_a_part_or_a_large_folder() {
        let scan = scan();
        let find = |key| crate::find(&scan, key);
        assert_eq!((find("Git:app"), find("Git:app#build"), find("Caches:Node")), (vec![0, 1], vec![1], vec![2]));
        assert_eq!((find("Large folders:/home/ada/scratch"), find("Large folders:/home/ada")), (vec![3], vec![]));
    }

    #[test]
    fn a_large_folder_names_only_some_of_what_is_inside() {
        let mut scan = scan();
        scan.large_folders[0].units_inside = vec![0, 1, 0, 1, 0];
        let mut table = String::new();
        write(&mut table, &scan, false, None).unwrap_or_default();
        assert!(table.contains("(inside: app, Node, app and 2 more)"), "{table}");
    }

    #[test]
    fn the_json_is_sorted_and_keeps_both_numbers() {
        let json = crate::json::of(&scan(), None);
        let names: Vec<_> = json["units"].as_array().into_iter().flatten().map(|unit| &unit["name"]).collect();
        assert_eq!(names, ["Node", "app"]);
        let folder = &json["large_folders"][0];
        assert_eq!(folder["frees"], serde_json::json!({ "at_least": 2_000_000_000_u64, "at_most": 3_000_000_000_u64 }));
        assert_eq!(folder["units_inside"][0], json["units"][1]["key"]);
        let files: Vec<_> = json["large_files"].as_array().into_iter().flatten().map(|file| &file["path"]).collect();
        assert_eq!(files, ["/home/ada/video", "/home/ada/film"]);
    }
}
