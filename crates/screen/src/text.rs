//! How sizes, shares, names and paths are written.

use std::path::Path;

use gpui_kit::SharedString;

use crate::data::{Freed, Noun};

/// A size such as "187 GB". Units are powers of 1,000, because that is how disks are sold and how both systems count.
pub(crate) fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB", "PB"] {
        // What rounds to 1,000 of one unit is written as 1.0 of the next.
        if value < 999.5 {
            break;
        }
        value /= 1000.;
        unit = next;
    }
    let decimals = match unit {
        "B" | "KB" => 0,
        "MB" => usize::from(value < 9.5),
        _ => usize::from(value < 99.5),
    };
    format!("{value:.decimals$} {unit}")
}

/// What something frees. It says "up to" when part of it isn't certain.
pub(crate) fn freed(freed: Freed) -> String {
    let most = size(freed.at_most);
    if freed.at_least == freed.at_most { most } else { format!("up to {most}") }
}

/// A share such as "19%".
pub(crate) fn share(bytes: u64, of: u64) -> String {
    let percent = if of == 0 { 0. } else { bytes as f64 / of as f64 * 100. };
    match percent {
        0. => "0%".to_owned(),
        ..0.05 => "<0.1%".to_owned(),
        0.05..9.95 => format!("{percent:.1}%"),
        _ => format!("{percent:.0}%"),
    }
}

/// A number with its word, such as "7 branches".
pub(crate) fn count(count: usize, noun: &Noun) -> String {
    format!("{} {}", grouped(count), if count == 1 { &noun.one } else { &noun.many })
}

/// A number with a comma for each thousand.
pub(crate) fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// "a", "a and b", or "a, b and c".
pub(crate) fn join(mut words: Vec<String>) -> String {
    let last = words.pop().unwrap_or_default();
    if words.is_empty() { last } else { format!("{} and {last}", words.join(", ")) }
}

/// A name on one line, with nothing in it that hides or reorders what it says.
///
/// A file name can hold line breaks, and characters that make `gnp.exe` read as `exe.png`. Someone who is about to
/// remove a file has to see its real name.
pub(crate) fn name(name: &str) -> SharedString {
    let shown = |c: char| match c {
        '\n' | '\r' => '\u{23ce}',
        '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '\u{fffd}',
        c if c.is_control() => '\u{fffd}',
        c => c,
    };
    if name.is_empty() {
        return "(no name)".into();
    }
    if name.chars().all(|c| shown(c) == c) {
        return name.to_owned().into();
    }
    name.chars().map(shown).collect::<String>().into()
}

/// A path as people write it, with `~` for the home folder. Bytes that aren't text show as a question mark in a box.
pub(crate) fn path(path: &Path, home: Option<&Path>) -> SharedString {
    if let Some(inside) = home.and_then(|home| path.strip_prefix(home).ok()) {
        let inside = inside.to_string_lossy();
        return name(&if inside.is_empty() { "~".to_owned() } else { format!("~/{inside}") });
    }
    name(&path.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt as _};

    use super::*;

    #[test]
    fn sizes_keep_three_digits_at_most() {
        let cases = [
            (0, "0 B"),
            (999, "999 B"),
            (1_000, "1 KB"),
            (9_400_000, "9.4 MB"),
            (31_400_000, "31 MB"),
            (999_600_000, "1.0 GB"),
            (17_800_000_000, "17.8 GB"),
            (99_600_000_000, "100 GB"),
            (999_600_000_000, "1.0 TB"),
            (3_600_000_000_000, "3.6 TB"),
        ];
        for (bytes, expected) in cases {
            assert_eq!(size(bytes), expected);
        }
    }

    #[test]
    fn a_share_is_never_rounded_to_nothing() {
        assert_eq!(share(187, 994), "19%");
        assert_eq!(share(47, 994), "4.7%");
        assert_eq!(share(1, 1_000_000), "<0.1%");
        assert_eq!(share(0, 994), "0%");
        assert_eq!(share(5, 0), "0%");
    }

    #[test]
    fn what_is_not_certain_is_never_promised() {
        assert_eq!(freed(Freed { at_least: 400_000_000, at_most: 400_000_000 }), "400 MB");
        assert_eq!(freed(Freed { at_least: 0, at_most: 400_000_000 }), "up to 400 MB");
    }

    #[test]
    fn a_name_cannot_hide_what_it_says() {
        assert_eq!(name("two\nlines"), "two\u{23ce}lines");
        assert_eq!(name("photo\u{202e}gnp.exe"), "photo\u{fffd}gnp.exe");
        assert_eq!(name("bell\u{7}"), "bell\u{fffd}");
        assert_eq!(name("👩‍💻 مشروع 项目"), "👩‍💻 مشروع 项目");
        assert_eq!(name(""), "(no name)");
    }

    #[test]
    fn paths_are_short_and_survive_bytes_that_are_not_text() {
        let home = Some(Path::new("/home/me"));
        assert_eq!(path(Path::new("/home/me/dev/x"), home), "~/dev/x");
        assert_eq!(path(Path::new("/home/me"), home), "~");
        assert_eq!(path(Path::new("/home/meg"), home), "/home/meg");
        assert_eq!(path(Path::new(OsStr::from_bytes(b"/tmp/a\xffb")), home), "/tmp/a\u{fffd}b");
    }

    #[test]
    fn counts_read_like_a_sentence() {
        let noun = Noun { one: "branch".into(), many: "branches".into() };
        assert_eq!(count(1, &noun), "1 branch");
        assert_eq!(count(1_500, &noun), "1,500 branches");
        assert_eq!(join(vec!["a".into(), "b".into(), "c".into()]), "a, b and c");
        assert_eq!(join(vec!["a".into()]), "a");
    }
}
