//! Reads launchers: desktop entries, services, drop-ins and D-Bus services. A command can start a program in
//! more ways than this could ever follow. So it says which names and paths a launcher has in it, and not what
//! the command does.

use std::{
    collections::{HashSet, VecDeque},
    ffi::OsStr,
    path::{Path, PathBuf},
};

use reclaim_core::read_file;

use super::super::list;

/// What can have a command in it, apart from the drop-ins that change a service.
const EXTENSIONS: [&str; 3] = ["desktop", "service", "socket"];
/// In a service, these say how to run the command after them.
const PREFIXES: [char; 6] = ['-', '@', ':', '+', '!', '|'];
/// What is between two words or paths in a command.
const SEPARATORS: [char; 12] = [' ', ';', '&', '|', '<', '>', '(', ')', '`', ',', '=', ':'];
/// How a command writes the home folder.
const HOME: [&str; 4] = ["%h", "~", "$HOME", "${HOME}"];

pub struct Launcher {
    pub file: PathBuf,
    /// Such as `org.example.Editor` for `org.example.Editor.desktop`.
    pub id: String,
    pub is_entry: bool,
    pub title: Option<String>,
    pub class: Option<String>,
    /// All commands, also those in its menu, and those that run before or after.
    pub commands: Vec<Command>,
    /// What else can name the program: its id, its titles, and folders and settings that it gets.
    others: Vec<String>,
    starts_something: bool,
}

pub struct Command {
    /// Whether the launcher is there to start this. It isn't if there are several.
    pub is_main: bool,
    /// The name or path of what it starts, and what that gets.
    pub program: String,
    arguments: Vec<String>,
    /// Whether it sets something for the program first.
    has_settings: bool,
    /// Every word, also those inside of what a shell gets to read.
    words: Vec<String>,
    /// The words and the command itself to look for names in, without quotes and web addresses. In `C:\notes`,
    /// only the command has the name.
    texts: [String; 2],
}

/// Who splits a text into words. All of them know quotes, and a `\` before a character that means itself.
#[derive(Clone, Copy, PartialEq)]
enum Reader {
    Desktop,
    /// It also has signs such as `\x20` for a space, and reads them between all quotes.
    Systemd,
    /// For it, `;` and the like end a word too.
    Shell,
}

/// The launchers in some folders, and then with `is_deep` those in the folders below. A link to a folder isn't
/// followed there, because it can lead to anything. No folder comes twice, because some are in others.
pub fn files(folders: &[PathBuf], is_deep: bool) -> Vec<PathBuf> {
    let (mut files, mut seen, mut left) = (Vec::new(), HashSet::new(), VecDeque::from(folders.to_vec()));
    while let Some(folder) = left.pop_front() {
        if !folder.canonicalize().is_ok_and(|folder| seen.insert(folder)) {
            continue;
        }
        let is_folder = |path: &PathBuf| path.is_dir() && !path.is_symlink();
        let (below, here): (Vec<_>, Vec<_>) = list(&folder).into_iter().partition(is_folder);
        files.extend(here.into_iter().filter(|file| is_launcher(file)));
        left.extend(below.into_iter().filter(|_| is_deep));
    }
    files
}

fn is_launcher(file: &Path) -> bool {
    let extension = file.extension().and_then(OsStr::to_str).unwrap_or_default();
    EXTENSIONS.contains(&extension) || changed_by(file).is_some()
}

/// A drop-in is in a folder such as `editor.service.d`, and changes that service.
fn changed_by(file: &Path) -> Option<PathBuf> {
    file.extension().filter(|extension| *extension == "conf")?;
    file.parent()?.file_name()?.to_string_lossy().strip_suffix(".d").map(PathBuf::from)
}

impl Launcher {
    pub fn read(file: PathBuf) -> Self {
        let content = read_file(&file);
        let is_entry = file.extension().is_some_and(|extension| extension == "desktop");
        let (main_group, main_key) = if is_entry { ("[Desktop Entry]", "Exec") } else { ("[Service]", "ExecStart") };
        let described = changed_by(&file);
        let id = described.as_ref().unwrap_or(&file).file_stem().unwrap_or_default();
        let mut launcher = Self {
            id: id.to_string_lossy().into_owned(),
            is_entry,
            title: None,
            class: None,
            commands: Vec::new(),
            others: Vec::new(),
            // Nobody knows what one starts that can't be read.
            starts_something: content.is_none() && file.is_file(),
            file,
        };
        let text = String::from_utf8_lossy(&content.unwrap_or_default()).into_owned();
        let (mut group, mut mains) = (String::new(), Vec::new());
        for line in lines(&text, is_entry) {
            let line = line.trim();
            if line.starts_with('[') {
                line.clone_into(&mut group);
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            let (key, value, is_main_group) = (key.trim(), value.trim(), group == main_group);
            if value.is_empty() {
                continue;
            }
            if key.starts_with("Exec") || key == "TryExec" {
                mains.extend((is_main_group && key == main_key).then_some(launcher.commands.len()));
                let command = if is_entry { value } else { value.trim_start_matches(PREFIXES) };
                launcher.commands.push(Command::new(command, is_entry));
                launcher.starts_something = true;
                continue;
            }
            if is_main_group && key == "Name" {
                launcher.title.get_or_insert_with(|| value.to_owned());
            }
            if is_main_group && key == "StartupWMClass" {
                launcher.class.get_or_insert_with(|| value.to_owned());
            }
            let names_it = ["Name", "Description", "StartupWMClass", "Environment", "EnvironmentFile"].contains(&key);
            if names_it || key.ends_with("Directory") || is_entry && key == "Path" {
                launcher.others.push(value.to_owned());
            }
        }
        if let [main] = mains[..] {
            launcher.commands[main].is_main = true;
        }
        // Each of these can have signs too, and in `C:\notes` it is none.
        launcher.others.push(launcher.id.clone());
        let read = launcher.others.iter().map(|text| split(text, Reader::Systemd).join(" ")).collect::<Vec<_>>();
        launcher.others.extend(read);
        launcher
    }

    /// Whether it says the name of what it starts, apart from its commands.
    pub fn is_named(&self, name: &str) -> bool {
        self.starts_something && self.others.iter().any(|text| has_name(text, name))
    }
}

/// A service can continue a command on the next line, with comments in between. Two `\` are only a sign for one.
fn lines(text: &str, is_entry: bool) -> Vec<String> {
    let (mut lines, mut line) = (Vec::new(), String::new());
    for part in text.lines().map(str::trim_start).filter(|part| !part.starts_with(['#', ';'])) {
        let continues = !is_entry && (part.len() - part.trim_end_matches('\\').len()) % 2 == 1;
        if continues {
            line.extend([&part[..part.len() - 1], " "]);
        } else {
            lines.push(std::mem::take(&mut line) + part);
        }
    }
    lines.push(line);
    lines
}

impl Command {
    fn new(command: &str, is_entry: bool) -> Self {
        // An entry has signs in all of its values, which go before anything else reads them. Not everyone who
        // writes a file by hand knows which reader it gets, so the words of the other one count too.
        let in_entry = split(&without_signs(command), Reader::Desktop);
        let in_service = split(command, Reader::Systemd);
        let mut words = Vec::new();
        in_entry.iter().chain(&in_service).for_each(|word| add_words(word, 0, &mut words));
        let mut arguments = VecDeque::from(if is_entry { in_entry } else { in_service });
        let mut program = arguments.pop_front().unwrap_or_default();
        // This only sets something for a program, and starts it as without that. With an option or a `PATH` of
        // its own, it can start another one, and then the next word isn't a program.
        let (mut is_env, mut has_settings) = (["env", "/bin/env", "/usr/bin/env"].contains(&program.as_str()), false);
        while is_env {
            program = arguments.pop_front().unwrap_or_default();
            is_env = is_setting(&program);
            has_settings |= is_env;
        }
        let texts = [&words.join(" "), command].map(without_quotes_and_addresses);
        Self { is_main: false, program, arguments: arguments.into(), has_settings, texts, words }
    }

    /// Whether the program gets nothing but options without a value, and what the user opens. Anything else
    /// could be a script, or lead to one.
    pub fn has_only_options(&self) -> bool {
        let is_option = |argument: &String| match argument.strip_prefix("--") {
            Some(option) => !option.contains('='),
            None => {
                ["%f", "%F", "%u", "%U"].contains(&argument.as_str())
                    || argument.len() == 2 && argument.starts_with('-')
            }
        };
        !self.has_settings && self.arguments.iter().all(is_option)
    }

    /// Each word or path that has the name in it.
    pub fn mentions<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.texts.iter().flat_map(move |text| {
            places(text, name).map(move |(start, end)| {
                let word_start = text[..start].rfind(SEPARATORS).map_or(0, |separator| separator + 1);
                &text[word_start..text[end..].find(SEPARATORS).map_or(text.len(), |separator| end + separator)]
            })
        })
    }

    /// Whether it is two commands, which only a service can write like this.
    pub fn has_two(&self) -> bool {
        self.arguments.iter().any(|argument| argument == ";")
    }

    /// Everything from a place where a path starts to the end of its word, as `/a:/b` and `/b` in `-I/a:/b`.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.words.iter().flat_map(|word| {
            let is_part = |character: char| character.is_alphanumeric() || "._-/~".contains(character);
            let others = word.char_indices().filter(move |(_, character)| !is_part(*character));
            let starts = [0].into_iter().chain(others.map(|(index, other)| index + other.len_utf8()));
            let paths = starts.map(|start| &word[start..]).flat_map(|text| {
                // An option can be right before its path, as in `-e/bin/sh` or `-e%h/start`.
                let option = text.strip_prefix('-').into_iter();
                let in_option =
                    option.flat_map(|text| [text.find('/'), text.find(['%', '$'])].map(|at| at.map(|at| &text[at..])));
                [Some(text)].into_iter().chain(in_option).flatten()
            });
            paths.filter(|path| path.starts_with('/') || without_home(path).is_some())
        })
    }
}

/// What is after the home folder, if a text starts with it.
pub fn without_home(text: &str) -> Option<&str> {
    HOME.iter().find_map(|home| text.strip_prefix(home))
}

fn is_quote(character: char) -> bool {
    ['"', '\'', '\\'].contains(&character)
}

/// Adds a word, and what is in it if a shell gets to read it, as after `sh -c`. That can have such a word again.
fn add_words(word: &str, depth: usize, words: &mut Vec<String>) {
    // With this, the home folder has only characters that a path can have.
    words.push(word.replace("${HOME}", "$HOME"));
    if depth < 3 && word.contains(|character| is_quote(character) || Reader::Shell.ends_word(character)) {
        split(word, Reader::Shell).iter().for_each(|word| add_words(word, depth + 1, words));
    }
}

impl Reader {
    fn ends_word(self, character: char) -> bool {
        " \t\n".contains(character) || self == Self::Shell && ";&|<>()`".contains(character)
    }

    /// Whether a `\` goes and leaves only this character after it.
    fn takes(self, character: char, is_quoted: bool) -> bool {
        match self {
            Self::Systemd => is_quote(character),
            _ => !is_quoted || ['"', '\\', '$', '`'].contains(&character),
        }
    }
}

fn split(text: &str, reader: Reader) -> Vec<String> {
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    let mut left = text.chars();
    while let Some(character) = left.next() {
        match character {
            '\\' if quote != Some('\'') || reader == Reader::Systemd => {
                let word = word.get_or_insert_default();
                let sign = (reader == Reader::Systemd).then(|| sign(left.as_str())).flatten();
                if let Some((meaning, length)) = sign {
                    word.push(meaning);
                    left = left.as_str()[length..].chars();
                    continue;
                }
                let next = left.next();
                if !next.is_some_and(|next| reader.takes(next, quote.is_some())) {
                    word.push('\\');
                }
                word.extend(next);
            }
            '"' | '\'' if quote.is_none() => {
                word.get_or_insert_default();
                quote = Some(character);
            }
            _ if quote == Some(character) => quote = None,
            _ if quote.is_none() && reader.ends_word(character) => words.extend(word.take()),
            _ => word.get_or_insert_default().push(character),
        }
    }
    // A quote that never ends isn't one, as in `it's`.
    if quote.is_some() {
        return text
            .split(|character| reader.ends_word(character))
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect();
    }
    words.extend(word);
    words
}

/// What a sign after a `\` stands for, and how long it is.
fn sign(text: &str) -> Option<(char, usize)> {
    match text.chars().next()? {
        's' => Some((' ', 1)),
        't' => Some(('\t', 1)),
        'n' => Some(('\n', 1)),
        'r' => Some(('\r', 1)),
        'x' => Some((char::from(u8::from_str_radix(text.get(1..3)?, 16).ok()?), 3)),
        _ => None,
    }
}

/// The value of an entry without its signs. A `\` before any other character stays.
fn without_signs(value: &str) -> String {
    let (mut text, mut left) = (String::new(), value);
    while let Some((before, after)) = left.split_once('\\') {
        text.push_str(before);
        let sign = if after.starts_with('\\') { Some(('\\', 1)) } else { sign(after) };
        let (meaning, length) = sign.unwrap_or(('\\', 0));
        text.push(meaning);
        left = &after[length..];
    }
    text + left
}

/// Whether a word sets something that doesn't change which program a name leads to.
fn is_setting(word: &str) -> bool {
    let is_part = |character: char| character.is_ascii_alphanumeric() || character == '_';
    word.split_once('=').is_some_and(|(name, _)| name != "PATH" && name.chars().all(is_part))
}

/// Only what surely belongs to an address goes, because a shell can run something inside of it.
fn without_quotes_and_addresses(command: &str) -> String {
    let is_address = |character: char| character.is_ascii_alphanumeric() || "-._~:/?#@%+=,".contains(character);
    let mut text = command.replace(char::is_whitespace, " ");
    for start in ["http://", "https://"] {
        while let Some(start) = text.find(start) {
            let end =
                text[start..].find(|character| !is_address(character)).map_or(text.len(), |length| start + length);
            text.replace_range(start..end, "");
        }
    }
    text.replace(is_quote, "")
}

/// Whether a text could mean a program with this name. `notes.AppImage`, `org.example.Notes` and `my-notes`
/// all can, because nobody knows which name the program uses for its folders. `notes2` is another one. This is
/// only for names in ASCII, because of the upper and lower case.
pub fn has_name(text: &str, name: &str) -> bool {
    places(text, name).next().is_some()
}

/// Where a text has a name, in upper or lower case.
fn places(text: &str, name: &str) -> impl Iterator<Item = (usize, usize)> {
    let (text, name) = (text.to_ascii_lowercase(), name.to_ascii_lowercase());
    let mut from = 0;
    std::iter::from_fn(move || {
        loop {
            let start = from + text.get(from..)?.find(&name)?;
            let end = start + name.len();
            from = end;
            let is_longer =
                text[..start].ends_with(char::is_alphanumeric) || text[end..].starts_with(char::is_alphanumeric);
            if !is_longer {
                return Some((start, end));
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{Reader, split, without_signs};

    /// GLib, systemd and Bash read these like this.
    #[test]
    fn a_command_has_the_words_that_its_real_reader_sees() {
        let entry = |text: &str| split(&without_signs(text), Reader::Desktop);
        for (text, words) in ENTRIES {
            assert_eq!(entry(text), *words, "{text}");
        }
        for (text, words) in SERVICES {
            assert_eq!(split(text, Reader::Systemd), *words, "{text}");
        }
        for (text, words) in SHELL {
            assert_eq!(split(text, Reader::Shell), *words, "{text}");
        }
    }

    const ENTRIES: &[(&str, &[&str])] = &[
        (r#"a "b c" 'd e' "f"g"#, &["a", "b c", "d e", "fg"]),
        (r"a\\ b c\\\\d", &["a b", r"c\d"]),
        (r#"a\sb "c\sd" e\tf g\nh i\rj"#, &["a", "b", "c d", "e", "f", "g", "h", "i\rj"]),
        (r#""a\\"b\\\\c\\$d\\`e\\fg" 'h\\i'"#, &[r#"a"b\c$d`e\fg"#, r"h\i"]),
        (r#"a "" """#, &["a", "", ""]),
        (r"'h\\\\i'", &[r"h\\i"]),
        ("a&b;c(d)|e ;", &["a&b;c(d)|e", ";"]),
        ("a\u{a0}b", &["a\u{a0}b"]),
    ];
    const SERVICES: &[(&str, &[&str])] = &[
        (r#"a "b c" 'd e' "f"g"#, &["a", "b c", "d e", "fg"]),
        (r#"a\x20b 'c\x20d' "e\sf" \x2dg"#, &["a b", "c d", "e f", "-g"]),
        (r#"'a\'b' "c\"d" e\\f g\"h"#, &["a'b", r#"c"d"#, r"e\f", r#"g"h"#]),
        (r#"a\qb 'c\qd' "e\qf" g\ h"#, &[r"a\qb", r"c\qd", r"e\qf", r"g\ h"]),
        (r"a\tb c\nd e\rf", &["a\tb", "c\nd", "e\rf"]),
        (r#"a "" """#, &["a", "", ""]),
        (r"a;b ; c&d (e) \;", &["a;b", ";", "c&d", "(e)", r"\;"]),
        ("a\u{a0}b", &["a\u{a0}b"]),
    ];
    const SHELL: &[(&str, &[&str])] = &[
        (r#"a "b c" 'd e' "f"g"#, &["a", "b c", "d e", "fg"]),
        (r"a\ b c\\d e\f", &["a b", r"c\d", "ef"]),
        (r#""a\"b\\c\$d\`e\fg" 'h\i'"#, &[r#"a"b\c$d`e\fg"#, r"h\i"]),
        (r#"a "b;c&d" 'e|f' g\;h"#, &["a", "b;c&d", "e|f", "g;h"]),
        (r"'h\\i' s\s\x20", &[r"h\\i", "ssx20"]),
        (r#"a "" """#, &["a", "", ""]),
        (r"'it'\''s' it\'s", &["it's", "it's"]),
        ("a\u{a0}b", &["a\u{a0}b"]),
        // Bash would run something here, so this is by its manual.
        ("a;b&c|d<e>f(g)h`i", &["a", "b", "c", "d", "e", "f", "g", "h", "i"]),
    ];

    /// None of them would start anything.
    #[test]
    fn a_quote_that_never_ends_is_a_character_like_any_other() {
        for reader in [Reader::Desktop, Reader::Systemd, Reader::Shell] {
            assert_eq!(split("it's \\ here", reader), ["it's", "\\", "here"]);
        }
    }
}
