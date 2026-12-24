use std::{
    cmp::Reverse,
    fmt::{self, Write},
};

use reclaim_core::{Freed, Scan, text};

pub(crate) fn write(output: &mut String, scan: &Scan, with_parts: bool, selection: Option<Freed>) -> fmt::Result {
    let sizes = scan.sizes();
    let mut rows = Vec::new();
    for found in &scan.units {
        let size: u64 = sizes[found.holders()].iter().sum();
        let holders: Vec<_> = found.holders().collect();
        let place = found.unit.place.as_deref().map_or_else(|| found.kind.clone(), text);
        let mut lines = row(size, &freed(scan.frees(&holders)), &format!("{}  {place}", found.unit.name));
        if with_parts {
            for (holder, part) in found.holders().zip(&found.unit.parts) {
                let paths: Vec<_> = part.paths.iter().map(|path| text(path)).collect();
                let name = format!("    {}  {}", part.name, paths.join(", "));
                lines += &row(sizes[holder], &freed(scan.frees(&[holder])), &name);
            }
        }
        rows.push((size, lines));
    }
    let parts = sizes.len() - scan.large_files.len();
    for (path, size) in scan.large_files.iter().zip(&sizes[parts..]) {
        rows.push((*size, row(*size, "", &format!("Large file  {}", text(path)))));
    }
    rows.sort_by_key(|(size, _)| Reverse(*size));

    writeln!(output, "{:>10}  {:>24}", "Size", "Clearing it frees")?;
    output.extend(rows.into_iter().map(|(_, lines)| lines));
    writeln!(output)?;
    output.push_str(&row(scan.everything_else(), "", "Everything else"));
    output.push_str(&row(scan.space.free, "", "Free space"));
    let remainder = if scan.is_whole_disk {
        "Couldn't be read, or used by the file system"
    } else {
        "Outside this folder, couldn't be read, or used by the file system"
    };
    output.push_str(&row(scan.remainder(), "", remainder));
    output.push_str(&row(scan.space.size, "", "Size of the disk"));

    if let Some(selection) = selection {
        writeln!(output, "\nClearing the selection frees {}.", freed(selection))?;
    }
    if !scan.unreadable.is_empty() {
        writeln!(output, "\nCouldn't be read:")?;
        for folder in &scan.unreadable {
            writeln!(output, "  {}  ({})", text(&folder.path), folder.reason)?;
        }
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

fn row(size: u64, frees: &str, name: &str) -> String {
    format!("{:>10}  {frees:>24}  {name}\n", bytes(size))
}

fn freed(freed: Freed) -> String {
    let (at_least, at_most) = (bytes(freed.at_least), bytes(freed.at_most));
    if at_least == at_most {
        at_least
    } else if freed.at_least == 0 {
        format!("up to {at_most}")
    } else {
        format!("{at_least}, up to {at_most}")
    }
}

/// In powers of 1000, as disks are sold and as macOS shows them. Stops at GB, so the rows visibly add
/// up to the size of the disk.
#[expect(clippy::cast_precision_loss)]
fn bytes(bytes: u64) -> String {
    let mut amount = bytes as f64;
    let mut unit = "B";
    for larger in ["kB", "MB", "GB"] {
        if amount < 999.95 {
            break;
        }
        amount /= 1000.0;
        unit = larger;
    }
    if unit == "B" { format!("{amount} B") } else { format!("{amount:.1} {unit}") }
}
