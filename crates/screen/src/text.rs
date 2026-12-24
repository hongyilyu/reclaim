//! How sizes, shares, names and paths are written.

use std::path::Path;

use gpui_kit::SharedString;
use unicode_segmentation::UnicodeSegmentation as _;

use crate::data::{Freed, Noun};

/// A size such as "187 GB", as it is written everywhere on the screen. Units are powers of 1,000, because that is how
/// disks are sold and how both systems count.
#[must_use]
pub fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    let mut unit = "B";
    for next in ["kB", "MB", "GB", "TB", "PB"] {
        // What rounds to 1,000 of one unit is written as 1.0 of the next.
        if value < 999.5 {
            break;
        }
        value /= 1000.;
        unit = next;
    }
    let decimals = match unit {
        "B" | "kB" => 0,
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

/// How many there are of each, such as "3 worktrees and 1 branch".
pub(crate) fn counts<'a>(nouns: impl Iterator<Item = &'a Noun>) -> String {
    let mut counts: Vec<(&Noun, usize)> = Vec::new();
    for noun in nouns {
        match counts.iter_mut().find(|(other, _)| *other == noun) {
            Some((_, count)) => *count += 1,
            None => counts.push((noun, 1)),
        }
    }
    join(counts.into_iter().map(|(noun, all)| count(all, noun)).collect())
}

/// The start and the end of a text that is too long. A message about a path says what is wrong at its end.
pub(crate) fn shortened(text: &str, most: usize) -> SharedString {
    let characters: Vec<_> = text.graphemes(true).collect();
    if characters.len() <= most {
        return text.to_owned().into();
    }
    let end = most / 3;
    format!("{}…{}", characters[..most - end].concat(), characters[characters.len() - end..].concat()).into()
}

/// The same text with a capital letter at its start.
#[must_use]
pub fn capitalized(text: &str) -> String {
    let mut characters = text.chars();
    characters.next().map(|first| first.to_uppercase().chain(characters).collect()).unwrap_or_default()
}

/// The first three and how many more there are, such as "a, b, c and 4 more".
#[must_use]
pub fn few(mut words: Vec<String>) -> String {
    const FEW: usize = 3;
    // The last one takes no more space than its number.
    if words.len() > FEW + 1 {
        let more = words.split_off(FEW).len();
        words.push(format!("{} more", grouped(more)));
    }
    join(words)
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

/// A message on one line, with nothing in it that hides or reorders what it says.
///
/// A file name can hold line breaks, and characters that make `gnp.exe` read as `exe.png`. Someone who is about to
/// remove a file has to see its real name. Backslashes stay, because the app has already used them for bytes that
/// aren't text.
pub(crate) fn message(message: &str) -> SharedString {
    let mut shown = String::new();
    message.chars().for_each(|c| push(&mut shown, c));
    shown.into()
}

/// A name, written like a message. Spaces at its ends would be overlooked, so then it is in quotes.
pub(crate) fn name(name: &str) -> SharedString {
    let is_blank = |c: Option<char>| c.is_some_and(char::is_whitespace);
    match message(name) {
        shown if shown.is_empty() => "(no name)".into(),
        shown if is_blank(shown.chars().next()) || is_blank(shown.chars().last()) => format!("\"{shown}\"").into(),
        shown => shown,
    }
}

/// A path as people write it, with `~` for the home folder. Two paths look the same only if they differ in what emoji
/// and some scripts need. Bytes that aren't text are written as `\xFF`. Backslashes are written as their number, and so
/// are spaces at the ends of a name, and everywhere the spaces that look like the usual one.
pub(crate) fn path(path: &Path, home: &Path) -> SharedString {
    // The top folder is nobody's home.
    let (start, inside) = match path.strip_prefix(home) {
        Ok(inside) if home.parent().is_none() || home.as_os_str().is_empty() => ("", home.join(inside)),
        Ok(inside) if inside.as_os_str().is_empty() => return "~".into(),
        Ok(inside) => ("~/", inside.to_owned()),
        Err(_) => ("", path.to_owned()),
    };
    let names = inside.as_os_str().as_encoded_bytes().split(|byte| *byte == b'/').map(|bytes| {
        let mut shown = String::new();
        let last = bytes.trim_ascii_end().len();
        let mut at = 0;
        for chunk in bytes.utf8_chunks() {
            for c in chunk.valid().chars() {
                let is_blank = c.is_whitespace() && (c != ' ' || at == 0 || at >= last);
                if is_blank || c == '\\' {
                    shown.extend(c.escape_unicode())
                } else {
                    push(&mut shown, c)
                }
                at += c.len_utf8();
            }
            shown.extend(chunk.invalid().iter().map(|byte| format!("\\x{byte:02X}")));
            at += chunk.invalid().len();
        }
        shown
    });
    from_the_left(&format!("{start}{}", names.collect::<Vec<_>>().join("/")))
}

/// A path or a part of one, so that it starts at the left. Text goes in the direction of its first letter otherwise.
pub(crate) fn from_the_left(path: &str) -> SharedString {
    const MARK: char = '\u{200e}';
    let first_letter = path.chars().find(|c| c.is_alphabetic());
    if first_letter.is_some_and(is_from_the_right) && !path.starts_with(MARK) {
        format!("{MARK}{path}").into()
    } else {
        path.to_owned().into()
    }
}

/// Whether a character is from a script that goes from right to left.
fn is_from_the_right(c: char) -> bool {
    matches!(
        c,
        '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}' | '\u{10800}'..='\u{10fff}'
            | '\u{1e800}'..='\u{1efff}'
    )
}

/// Adds a character, or its number if it would do something else than show itself.
fn push(shown: &mut String, c: char) {
    if c.is_control() || is_hidden(c) { shown.extend(c.escape_unicode()) } else { shown.push(c) }
}

/// Whether a character can't be seen, or changes the direction of the text around it. This is Unicode's list of
/// characters that a font may ignore, and those that break a line or note something.
///
/// Joiners and variation selectors aren't in it, because emoji and some scripts look wrong without them. The flags of
/// England, Scotland and Wales are made of characters that are, so they show as a black flag with numbers.
fn is_hidden(c: char) -> bool {
    matches!(
        c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180e}' | '\u{200b}'
            | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}'
            | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e00ff}' | '\u{e01f0}'..='\u{e0fff}'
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
            (1_000, "1 kB"),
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
    fn paths_show_spaces_that_would_be_overlooked() {
        let path = |of: &str, home: &str| path(Path::new(of), Path::new(home));
        assert_eq!(path("/home/me/ a/build ", "/home/me"), r"~/\u{20}a/build\u{20}");
        assert_eq!(path("/home/me/two words", "/home/me"), "~/two words");
        for no_home in ["", "/"] {
            assert_eq!(path("/srv/data", no_home), "/srv/data");
        }
    }

    #[test]
    fn a_name_cannot_hide_what_it_says() {
        assert_eq!(name("two\nlines"), r"two\u{a}lines");
        assert_eq!(name("photo\u{202e}gnp.exe"), r"photo\u{202e}gnp.exe");
        assert_eq!(name("👩‍💻 مشروع 项目"), "👩‍💻 مشروع 项目");
        assert_eq!(name(""), "(no name)");
        assert_eq!(name(" "), "\" \"");
        assert_eq!(name("build "), "\"build \"");
        assert_eq!(message(""), "", "only a name has to be something");
        assert_eq!(name("report\u{1d173}.pdf"), r"report\u{1d173}.pdf");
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
        assert_eq!(shown(b"/tmp/my file/ out "), r"/tmp/my file/\u{20}out\u{20}");
        assert_eq!(shown("/tmp/my\u{a0}file/out\u{3000}".as_bytes()), r"/tmp/my\u{a0}file/out\u{3000}");
    }

    #[test]
    fn a_path_starts_at_the_left_in_every_script() {
        let shown = |of: &str| path(Path::new(of), Path::new("/home/me"));
        assert_eq!(shown("/home/me/مشروع/.git"), "\u{200e}~/مشروع/.git");
        assert_eq!(shown("/home/me/שלום"), "\u{200e}~/שלום");
        assert_eq!(shown("/home/me/项目"), "~/项目");
        assert_eq!(shown("/srv/مشروع"), "/srv/مشروع", "it starts with a letter from the left");
        // This mark in a name is still written as its number.
        assert_eq!(shown("/home/me/\u{200e}a"), "~/\\u{200e}a");
    }

    #[test]
    fn what_is_too_long_keeps_its_start_and_its_end() {
        assert_eq!(shortened("just enough", 11), "just enough");
        assert_eq!(shortened("It didn't work: /a/long/path: no such file", 24), "It didn't work: …uch file");
        assert_eq!(shortened("👩‍👩‍👧‍👦👩‍👩‍👧‍👦👩‍👩‍👧‍👦👩‍👩‍👧‍👦", 3), "👩‍👩‍👧‍👦👩‍👩‍👧‍👦…👩‍👩‍👧‍👦");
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
        let names = |count: usize| few((1..=count).map(|at| at.to_string()).collect());
        assert_eq!([names(0), names(4), names(5)], ["", "1, 2, 3 and 4", "1, 2, 3 and 2 more"]);
    }
}
