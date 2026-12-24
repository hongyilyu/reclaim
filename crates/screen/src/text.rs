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

/// Free space after something is freed. It says "up to" when part of that isn't certain.
pub(crate) fn free_after(free: u64, freed: Freed) -> String {
    let after = size(free.saturating_add(freed.at_most));
    if freed.at_least == freed.at_most { after } else { format!("up to {after}") }
}

/// A name or a message on one line, with nothing in it that hides or reorders what it says.
///
/// A file name can hold line breaks, and characters that make `gnp.exe` read as `exe.png`. Someone who is about to
/// remove a file has to see its real name. Backslashes stay, because the app has already used them for bytes that
/// aren't text.
pub(crate) fn name(name: &str) -> SharedString {
    if name.is_empty() {
        return "(no name)".into();
    }
    let mut shown = String::new();
    name.chars().for_each(|c| push(&mut shown, c));
    if shown.trim().is_empty() { format!("\"{shown}\"").into() } else { shown.into() }
}

/// A path as people write it, with `~` for the home folder. Two paths look the same only if they differ in what emoji
/// and some scripts need. Bytes that aren't text are written as `\xFF`, and a backslash as `\u{5c}`.
pub(crate) fn path(path: &Path, home: &Path) -> SharedString {
    let (start, inside) = match path.strip_prefix(home) {
        Ok(inside) if inside.as_os_str().is_empty() => return "~".into(),
        Ok(inside) => ("~/", inside),
        Err(_) => ("", path),
    };
    let mut shown = start.to_owned();
    for chunk in inside.as_os_str().as_encoded_bytes().utf8_chunks() {
        for c in chunk.valid().chars() {
            if c == '\\' { shown.extend(c.escape_unicode()) } else { push(&mut shown, c) }
        }
        shown.extend(chunk.invalid().iter().map(|byte| format!("\\x{byte:02X}")));
    }
    shown.into()
}

/// Adds a character, or its number if it would do something else than show itself.
fn push(shown: &mut String, c: char) {
    let turns = matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    if c.is_control() || turns || is_invisible(c) { shown.extend(c.escape_unicode()) } else { shown.push(c) }
}

/// Whether a character takes no space and can't be seen. Joiners and variation selectors don't count, because emoji and
/// some scripts look wrong without them.
fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{ad}' | '\u{34f}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180e}' | '\u{200b}'
            | '\u{2028}' | '\u{2029}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
            | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}'
    )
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
        assert_eq!(name("two\nlines"), r"two\u{a}lines");
        assert_eq!(name("photo\u{202e}gnp.exe"), r"photo\u{202e}gnp.exe");
        assert_eq!(name("👩‍💻 مشروع 项目"), "👩‍💻 مشروع 项目");
        assert_eq!(name(""), "(no name)");
        assert_eq!(name(" "), "\" \"");
        assert_eq!(name("\t\n"), r"\u{9}\u{a}");
        assert_eq!(name("app\u{200b}"), r"app\u{200b}");
        assert_eq!(name("👩‍👧 می‌خواهم ❤️"), "👩‍👧 می‌خواهم ❤️", "joiners stay");
    }

    #[test]
    fn paths_are_short_and_never_look_the_same() {
        let shown = |bytes: &[u8]| path(Path::new(OsStr::from_bytes(bytes)), Path::new("/home/me"));
        assert_eq!(shown(b"/home/me/dev/x"), "~/dev/x");
        assert_eq!(shown(b"/home/me"), "~");
        assert_eq!(shown(b"/home/meg"), "/home/meg");
        assert_eq!(shown(b"/tmp/a\xffb"), r"/tmp/a\xFFb");
        assert_eq!(shown(b"/tmp/a\xfeb"), r"/tmp/a\xFEb");
        assert_eq!(shown(br"/tmp/a\xFFb"), r"/tmp/a\u{5c}xFFb");
    }

    #[test]
    fn free_space_that_is_not_certain_is_not_promised() {
        let (at_least, at_most) = (1_000_000_000, 3_000_000_000);
        assert_eq!(free_after(10_000_000_000, Freed { at_least, at_most }), "up to 13.0 GB");
        assert_eq!(free_after(10_000_000_000, Freed { at_least: at_most, at_most }), "13.0 GB");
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
