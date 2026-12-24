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
/// What names a program, or gives it a file or folder, apart from the keys that end in `Directory` or `Paths`.
const NAMING: [&str; 10] = [
    "Name",
    "Description",
    "StartupWMClass",
    "BusName",
    "SyslogIdentifier",
    "Environment",
    "EnvironmentFile",
    "LoadCredential",
    "StandardOutput",
    "StandardError",
];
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
    /// What else can name the program: its id, and what [`NAMING`] says.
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
    /// Whether a name alone can be any program with it. A service has folders of its own for that.
    pub looks_for_names: bool,
    /// Every word, also those inside of what a shell gets to read.
    words: Vec<String>,
    /// The words and the command itself to look for names in, without quotes and web addresses. In `C:\notes`,
    /// only the command has the name.
    texts: [String; 2],
}

/// Who reads a value or a text. All of them but the first know quotes, and a `\` before a character that means
/// itself.
#[derive(Clone, Copy, PartialEq)]
enum Reader {
    /// The desktop, for a value that is one path.
    Path,
    /// The desktop and D-Bus.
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
                let reader = match key {
                    "TryExec" => Reader::Path,
                    // D-Bus reads its services like the desktop reads an entry.
                    _ if is_entry || group == "[D-BUS Service]" => Reader::Desktop,
                    _ => Reader::Systemd,
                };
                let commands = if reader == Reader::Systemd { commands_of_service(value) } else { vec![value] };
                for command in commands {
                    mains.extend((is_main_group && key == main_key).then_some(launcher.commands.len()));
                    launcher.commands.push(Command::new(command, reader));
                }
                launcher.starts_something = true;
                continue;
            }
            if is_main_group && key == "Name" {
                launcher.title.get_or_insert_with(|| value.to_owned());
            }
            if is_main_group && key == "StartupWMClass" {
                launcher.class.get_or_insert_with(|| value.to_owned());
            }
            let names_it = NAMING.contains(&key) || key.ends_with("Directory") || key.ends_with("Paths");
            if names_it || is_entry && key == "Path" {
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
    fn new(command: &str, reader: Reader) -> Self {
        let mut arguments = VecDeque::from(reader.read(command));
        // Not everyone who writes a file by hand knows which reader it gets, so the words of the other one count too.
        let other = if reader == Reader::Systemd { Reader::Desktop } else { Reader::Systemd };
        let mut words = Vec::new();
        arguments.iter().chain(&other.read(command)).for_each(|word| add_words(word, &mut words));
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
        let looks_for_names = reader != Reader::Systemd;
        Self { is_main: false, program, arguments: arguments.into(), has_settings, looks_for_names, texts, words }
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

    /// Everything from a place where a path starts to the end of its word, as `/a:/b` and `/b` in `-I/a:/b`.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        let paths = self.words.iter().flat_map(|word| starts_of_paths(word).into_iter().map(|start| &word[start..]));
        paths.filter(|path| path.starts_with('/') || without_home(path).is_some())
    }
}

fn starts_of_paths(word: &str) -> Vec<usize> {
    let others = word.match_indices(|character| !is_in_path(character)).map(|(start, other)| start + other.len());
    let mut starts: Vec<_> = [0].into_iter().chain(others).collect();
    // An option can be right before its path, as in `-e/bin/sh` or `-e%h/start`.
    for start in starts.clone().into_iter().filter(|start| word[*start..].starts_with('-')) {
        starts.extend(['/', '%', '$'].iter().filter_map(|sign| Some(start + word[start..].find(*sign)?)));
    }
    starts
}

/// Whether a character is only a part of a path. Any other can be one too, or be where the path is over.
pub fn is_in_path(character: char) -> bool {
    character.is_alphanumeric() || "._-/~".contains(character)
}

/// What is after the home folder, if a text starts with it.
pub fn without_home(text: &str) -> Option<&str> {
    HOME.iter().find_map(|home| text.strip_prefix(home))
}

fn is_quote(character: char) -> bool {
    ['"', '\'', '\\'].contains(&character)
}

/// The commands in one value. For a service, a `;` between two spaces ends one, unless it is in quotes.
fn commands_of_service(value: &str) -> Vec<&str> {
    let (mut commands, mut start) = (Vec::new(), 0);
    for (end, _) in value.match_indices(';') {
        let [before, after] = [&value[start..end], &value[end + 1..]];
        let is_alone = before.ends_with([' ', '\t']) && (after.is_empty() || after.starts_with([' ', '\t']));
        if is_alone && words(before, Reader::Systemd).1 {
            commands.push(before);
            start = end + 1;
        }
    }
    commands.push(&value[start..]);
    let commands = commands.into_iter().map(|command| command.trim().trim_start_matches(PREFIXES));
    commands.filter(|command| !command.is_empty()).collect()
}

/// Adds a word, and what is in it if a shell gets to read it, as after `sh -c`. That can start another shell.
fn add_words(word: &str, words: &mut Vec<String>) {
    // With this, the home folder has only characters that a path can have.
    words.push(word.replace("${HOME}", "$HOME"));
    let parts = split(word, Reader::Shell);
    // Each part is shorter than the word, or there is nothing left to read.
    if parts != [word] {
        parts.iter().for_each(|part| add_words(part, words));
    }
}

impl Reader {
    fn read(self, text: &str) -> Vec<String> {
        // A `%` alone has a meaning for the first three, and for a service a `$` too. So they are written twice.
        let words = |text: &str| split(text, self).into_iter().map(|word| word.replace("%%", "%"));
        match self {
            Self::Path => vec![without_signs(text)],
            // An entry has signs in all of its values, which go before anything else reads them.
            Self::Desktop => words(&without_signs(text)).collect(),
            Self::Systemd => words(text).map(|word| word.replace("$$", "$")).collect(),
            Self::Shell => split(text, self),
        }
    }

    fn ends_word(self, character: u8) -> bool {
        b" \t\n".contains(&character) || self == Self::Shell && b";&|<>()`".contains(&character)
    }

    /// Whether a `\` goes and leaves only this character after it.
    fn takes(self, character: u8, is_quoted: bool) -> bool {
        match self {
            Self::Systemd => is_quote(char::from(character)),
            _ => !is_quoted || b"\"\\$`".contains(&character),
        }
    }
}

/// The words of a text. What is after a quote that never ends is one word, as in a comment with `it's`.
fn split(text: &str, reader: Reader) -> Vec<String> {
    words(text, reader).0
}

/// The words of a text, and whether each quote in it ends. A sign can stand for a part of a character, so this
/// reads bytes.
fn words(text: &str, reader: Reader) -> (Vec<String>, bool) {
    let (mut words, mut word, mut quote) = (Vec::new(), None::<Vec<u8>>, None);
    let mut left = text.as_bytes();
    while let [character, after @ ..] = left {
        let character = *character;
        left = after;
        match character {
            b'\\' if quote != Some(b'\'') || reader == Reader::Systemd => {
                let word = word.get_or_insert_default();
                let sign = (reader == Reader::Systemd).then(|| sign(left)).flatten();
                if let Some((meaning, length)) = sign {
                    word.push(meaning);
                    left = &left[length..];
                    continue;
                }
                let (next, after) = left.split_at(left.len().min(1));
                if !next.first().is_some_and(|next| reader.takes(*next, quote.is_some())) {
                    word.push(b'\\');
                }
                word.extend(next);
                left = after;
            }
            b'"' | b'\'' if quote.is_none() => {
                word.get_or_insert_default();
                quote = Some(character);
            }
            _ if quote == Some(character) => quote = None,
            _ if quote.is_none() && reader.ends_word(character) => words.extend(word.take()),
            _ => word.get_or_insert_default().push(character),
        }
    }
    words.extend(word);
    (words.iter().map(|word| String::from_utf8_lossy(word).into_owned()).collect(), quote.is_none())
}

/// What a sign after a `\` stands for, and how long it is.
fn sign(text: &[u8]) -> Option<(u8, usize)> {
    match text.first()? {
        b's' => Some((b' ', 1)),
        b't' => Some((b'\t', 1)),
        b'n' => Some((b'\n', 1)),
        b'r' => Some((b'\r', 1)),
        b'x' => Some((u8::from_str_radix(str::from_utf8(text.get(1..3)?).ok()?, 16).ok()?, 3)),
        _ => None,
    }
}

/// The value of an entry without its signs. A `\` before any other character stays.
fn without_signs(value: &str) -> String {
    let (mut text, mut left) = (String::new(), value);
    while let Some((before, after)) = left.split_once('\\') {
        text.push_str(before);
        let sign = if after.starts_with('\\') { Some((b'\\', 1)) } else { sign(after.as_bytes()) };
        let (meaning, length) = sign.unwrap_or((b'\\', 0));
        text.push(char::from(meaning));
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
    use super::{Reader, commands_of_service, split, without_signs};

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

    #[test]
    fn a_service_has_a_semicolon_on_its_own_between_two_commands() {
        for (value, commands) in [
            ("a b", &["a b"][..]),
            ("a ; b", &["a", "b"]),
            ("a\t;\t-b ;", &["a", "b"]),
            ("@a ; ; +b", &["a", "b"]),
            ("a ;b; c", &["a ;b; c"]),
            (r"a \; b", &[r"a \; b"]),
            ("a ' ; ' \" ; \" ; b", &["a ' ; ' \" ; \"", "b"]),
        ] {
            assert_eq!(commands_of_service(value), commands, "{value}");
        }
    }

    #[test]
    fn what_is_before_a_quote_that_never_ends_has_its_words() {
        for reader in [Reader::Desktop, Reader::Systemd, Reader::Shell] {
            assert_eq!(split("/my\\\\apps 'a b' # it's not", reader), [r"/my\apps", "a b", "#", "its not"]);
        }
    }
}
