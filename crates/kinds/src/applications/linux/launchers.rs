//! Reads launchers as text: desktop entries, services, drop-ins and D-Bus services. A command can start a
//! program in more ways than this could ever follow. So it doesn't try to, and says which names a launcher has
//! in it, and where it can't be read for sure.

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
    /// Which of them it is there for. Nothing if there are several.
    pub main: Option<usize>,
    /// What else can name the program: its titles, and folders and settings that it gets.
    others: Vec<String>,
    starts_something: bool,
}

pub struct Command {
    /// The name or path of what it starts.
    pub program: String,
    arguments: String,
    /// Whether it sets something for the program first.
    has_settings: bool,
    text: String,
    /// The command to look for names in, without quotes and web addresses. There can be two, because `\n` can
    /// be a space, or an `n` that a shell reads.
    texts: Vec<String>,
}

/// A path in a command. A quote before it can be only its own, or be around more, as in `sh -c "/bin/a; b"`. So
/// there are two ways to read it.
pub struct WrittenPath<'a> {
    /// Up to the first character that could be its end.
    pub word: &'a str,
    /// Up to the same quote as before it.
    pub quoted: Option<&'a str>,
    /// Otherwise it can go on, or has a character in it that means something else, as in `/my\ apps/editor`.
    pub is_certain: bool,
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
            main: None,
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
                launcher.commands.push(Command::new(command));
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
        launcher.main = mains.pop().filter(|_| mains.is_empty());
        launcher
    }

    /// Whether it says the name of what it starts, apart from its commands.
    pub fn is_named(&self, name: &str) -> bool {
        self.starts_something && self.others.iter().chain([&self.id]).any(|text| has_name(text, name))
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
    fn new(command: &str) -> Self {
        let (mut program, mut arguments) = first_word(command);
        // This only sets something for a program, and starts it as without that. With an option or a `PATH` of
        // its own, it can start another one, and then the next word isn't a program.
        let (mut is_env, mut has_settings) = (["env", "/bin/env", "/usr/bin/env"].contains(&program.as_str()), false);
        while is_env {
            (program, arguments) = first_word(arguments);
            is_env = is_setting(&program);
            has_settings |= is_env;
        }
        let mut texts = [&with_spaces(command), command].map(without_quotes_and_addresses).to_vec();
        texts.dedup();
        Self { program, arguments: arguments.to_owned(), has_settings, text: command.to_owned(), texts }
    }

    /// Whether the program gets nothing but options without a value, and what the user opens. Anything else
    /// could be a script, or lead to one.
    pub fn has_only_options(&self) -> bool {
        let is_option = |argument: &str| match argument.strip_prefix("--") {
            Some(option) => !option.contains('='),
            None => ["%f", "%F", "%u", "%U"].contains(&argument) || argument.len() == 2 && argument.starts_with('-'),
        };
        !self.has_settings && self.arguments.split_whitespace().all(is_option)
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

    /// Every path that says where it starts.
    pub fn paths(&self) -> impl Iterator<Item = WrittenPath<'_>> {
        let text = self.text.as_str();
        let is_part = |character: char| character.is_alphanumeric() || "._-/~%$}".contains(character);
        let others = text.char_indices().filter(move |(_, character)| !is_part(*character));
        let words = [0].into_iter().chain(others.map(|(index, character)| index + character.len_utf8()));
        words.filter_map(|word| {
            // An option can be right before its path, as in `-e/bin/sh`.
            let option = text[word..].starts_with('-').then(|| text[word..].find(|end| end == '/' || is_end(end)));
            written_path(text, word + option.unwrap_or(Some(0))?)
        })
    }
}

fn written_path(text: &str, start: usize) -> Option<WrittenPath<'_>> {
    let (before, path) = text.split_at(start);
    let is_path = |path: &str| path.starts_with(['/', '"', '\'']);
    if !path.starts_with('/') && !without_home(path).is_some_and(is_path) {
        return None;
    }
    let end = path.find(is_end).map_or(text.len(), |length| start + length);
    let word = &text[start..end];
    let Some(bare) = before.strip_suffix(['"', '\'']) else {
        return Some(WrittenPath { word, quoted: None, is_certain: ends_clearly(text, end) });
    };
    // Inside of other quotes, the quotes of the path are written with a `\` or more.
    let quote = &before[bare.trim_end_matches('\\').len()..];
    let quoted = path.split_once(quote).map(|(quoted, _)| quoted);
    let quoted = quoted.filter(|quoted| ends_clearly(text, start + quoted.len() + quote.len()));
    let is_plain = quoted.is_some_and(|quoted| !quoted.contains(is_quote));
    Some(WrittenPath { word, quoted, is_certain: is_plain && (quoted == Some(word) || ends_clearly(text, end)) })
}

/// What is after the home folder, if a text starts with it.
pub fn without_home(text: &str) -> Option<&str> {
    HOME.iter().find_map(|home| text.strip_prefix(home))
}

/// Whether a path is surely over at this place. Without quotes, a shell never reads `;` and the like as a part
/// of it. After a `:` it can go on, and a quote can also begin a part of it.
fn ends_clearly(text: &str, end: usize) -> bool {
    let mut after = text[end..].chars();
    match after.next() {
        Some('\\') => false,
        Some(quote @ ('"' | '\'')) => text[..end].matches(quote).count() % 2 == 1 && ends_clearly(text, end + 1),
        Some(',' | '=' | ':') => after.next().is_none_or(|next| next == '/' || is_end(next)),
        Some(other) => is_end(other),
        None => true,
    }
}

fn is_end(character: char) -> bool {
    character.is_whitespace() || SEPARATORS.contains(&character) || is_quote(character)
}

fn is_quote(character: char) -> bool {
    ['"', '\'', '\\'].contains(&character)
}

/// The first word of a command, without quotes, and what is after it.
fn first_word(command: &str) -> (String, &str) {
    let mut is_quoted = false;
    let end = command.find(|character: char| {
        is_quoted ^= character == '"';
        character.is_whitespace() && !is_quoted
    });
    let (word, left) = command.split_at(end.unwrap_or(command.len()));
    (word.replace('"', ""), left.trim_start())
}

/// Whether a word sets something that doesn't change which program a name leads to.
fn is_setting(word: &str) -> bool {
    let is_part = |character: char| character.is_ascii_alphanumeric() || character == '_';
    word.split_once('=').is_some_and(|(name, _)| name != "PATH" && name.chars().all(is_part))
}

/// Services and entries have signs for spaces.
fn with_spaces(command: &str) -> String {
    ["\\x20", "\\s", "\\t", "\\n", "\\r"].iter().fold(command.to_owned(), |text, space| text.replace(space, " "))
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
