//! Desktop entries, services and what else starts programs, read as text. A command can start a program in
//! more ways than this could ever follow. So it doesn't try to, and only says which names are in there.

use std::{
    collections::{HashSet, VecDeque},
    ffi::OsStr,
    path::{Path, PathBuf},
};

use reclaim_core::read_file;

use super::super::list;

/// What can have a command in it. `conf` is for the drop-ins that change a service.
const EXTENSIONS: &[&str] = &["desktop", "service", "socket", "conf"];

pub struct Launcher {
    pub file: PathBuf,
    /// Such as `org.example.Editor` for `org.example.Editor.desktop`.
    pub id: String,
    pub is_entry: bool,
    pub title: Option<String>,
    pub class: Option<String>,
    /// What it is there to start. Nothing if there are several.
    pub main: Option<String>,
    /// All commands, also those in its menu, and those that run before or after.
    pub commands: Vec<String>,
}

/// The files in some folders that can be launchers, and then with `is_deep` those in the folders below. No
/// folder comes twice, because a link can lead back.
pub fn files(folders: &[PathBuf], is_deep: bool) -> Vec<PathBuf> {
    let (mut files, mut seen, mut left) = (Vec::new(), HashSet::new(), VecDeque::from(folders.to_vec()));
    while let Some(folder) = left.pop_front() {
        if !folder.canonicalize().is_ok_and(|folder| seen.insert(folder)) {
            continue;
        }
        let (below, here): (Vec<_>, Vec<_>) = list(&folder).into_iter().partition(|path| path.is_dir());
        let is_launcher =
            |file: &PathBuf| file.extension().is_some_and(|found| EXTENSIONS.iter().any(|one| found == *one));
        files.extend(here.into_iter().filter(is_launcher));
        left.extend(below.into_iter().filter(|_| is_deep));
    }
    files
}

impl Launcher {
    /// One that can't be read has nothing in it.
    pub fn read(file: PathBuf) -> Option<Self> {
        let text = String::from_utf8_lossy(&read_file(&file).unwrap_or_default()).into_owned();
        let is_entry = file.extension().is_some_and(|extension| extension == "desktop");
        let (main_group, main_key) = if is_entry { ("[Desktop Entry]", "Exec") } else { ("[Service]", "ExecStart") };
        let mut launcher = Self {
            id: id(&file, is_entry)?,
            file,
            is_entry,
            title: None,
            class: None,
            main: None,
            commands: Vec::new(),
        };
        let (mut group, mut mains) = (String::new(), Vec::new());
        for line in joined_lines(&text) {
            if line.starts_with('[') {
                group = line;
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            let (key, value, is_main_group) = (key.trim(), value.trim(), group == main_group);
            match key {
                _ if value.is_empty() => {}
                "Name" if is_main_group => launcher.title = launcher.title.or(Some(value.to_owned())),
                "StartupWMClass" if is_main_group => launcher.class = launcher.class.or(Some(value.to_owned())),
                _ if key.starts_with("Exec") || key == "TryExec" => {
                    // In a service, these say how to run it.
                    let prefixes: &[char] = if is_entry { &[] } else { &['-', '@', ':', '+', '!', '|'] };
                    let command = value.trim_start_matches(prefixes).to_owned();
                    mains.extend((is_main_group && key == main_key).then(|| command.clone()));
                    launcher.commands.push(command);
                }
                _ => {}
            }
        }
        launcher.main = mains.pop().filter(|_| mains.is_empty());
        Some(launcher)
    }

    /// What it calls the program that it starts. Without a command it calls nothing.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        [Some(&self.id), self.class.as_ref()]
            .into_iter()
            .flatten()
            .filter(|_| !self.commands.is_empty())
            .map(String::as_str)
    }
}

/// A drop-in is in a folder such as `editor.service.d`. What is after `@` says which one of several this is.
fn id(file: &Path, is_entry: bool) -> Option<String> {
    let folder = file.parent().and_then(Path::file_name).and_then(OsStr::to_str);
    let changed = folder.and_then(|folder| folder.strip_suffix(".d")).filter(|_| !is_entry);
    let id = Path::new(changed.or(file.file_name()?.to_str())?).file_stem()?.to_str()?;
    Some(if is_entry { id } else { id.split('@').next()? }.to_owned())
}

/// A service can continue a command on the next line, with comments in between.
fn joined_lines(text: &str) -> Vec<String> {
    let (mut lines, mut line) = (Vec::new(), String::new());
    for part in text.lines().map(str::trim).filter(|part| !part.starts_with(['#', ';'])) {
        match part.strip_suffix('\\') {
            Some(start) => line.extend([start, " "]),
            None => lines.push(std::mem::take(&mut line) + part),
        }
    }
    lines.push(line);
    lines
}

/// The text of a command to look for names in: without quotes and web addresses, and with its spaces as
/// spaces, however they are written.
pub fn searchable(command: &str) -> String {
    let mut text = command.replace(char::is_whitespace, " ");
    for space in ["\\x20", "\\s", "\\t", "\\n", "\\r"] {
        text = text.replace(space, " ");
    }
    for address in ["http://", "https://"] {
        while let Some(start) = text.find(address) {
            let length = text[start..].find([' ', '"', '\'', ';', '&', '|', '<', '>', ')', '`']);
            text.replace_range(start..length.map_or(text.len(), |length| start + length), "");
        }
    }
    text.retain(|character| !['"', '\'', '\\'].contains(&character));
    text
}

/// What is between two words or paths in a command.
const SEPARATORS: [char; 12] = [' ', ';', '&', '|', '<', '>', '(', ')', '`', ',', '=', ':'];

pub fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(SEPARATORS).filter(|word| !word.is_empty())
}

/// Each word or path that has this name in it. `notes-app` and `notes.txt` are other names than `notes`.
pub fn mentions<'a>(text: &'a str, name: &str) -> impl Iterator<Item = &'a str> {
    let is_part = |character: char| character.is_alphanumeric() || ['_', '-', '+', '.'].contains(&character);
    text.match_indices(name).filter_map(move |(start, name)| {
        let (before, after) = (&text[..start], &text[start + name.len()..]);
        let is_longer = before.ends_with(is_part) || after.starts_with(is_part);
        let word_start = before.rfind(SEPARATORS).map_or(0, |separator| separator + 1);
        let word_end = after.find(SEPARATORS).map_or(text.len(), |separator| start + name.len() + separator);
        (!is_longer).then(|| &text[word_start..word_end])
    })
}
