//! Reads the logs that Git keeps of where a branch or a checkout was.

use std::{
    io,
    path::Path,
    time::{Duration, SystemTime},
};

use reclaim_core::{read_file, text};

/// Every place a branch or a checkout was at, from the first one Git still knows.
#[derive(Default)]
pub(crate) struct Log {
    entries: Vec<Entry>,
    /// Why some or all of it couldn't be read, although there is one.
    pub(crate) problem: Option<String>,
}

struct Entry {
    old: String,
    new: String,
    seconds: Option<u64>,
    message: String,
}

impl Entry {
    /// Two commits, a name and an email address, the time and its zone, a tab and a message.
    fn read(line: &[u8]) -> Option<Self> {
        let line = String::from_utf8_lossy(line);
        let (place, message) = line.split_once('\t').unwrap_or((&line, ""));
        let mut ids = place.splitn(3, ' ');
        let (old, new, rest) = (id(ids.next()?.as_bytes())?, id(ids.next()?.as_bytes())?, ids.next()?);
        // Something was there before or after.
        if is_nothing(&old) && is_nothing(&new) {
            return None;
        }
        let seconds = rest.rsplit_once("> ").and_then(|(_, time)| time.split(' ').next()?.parse().ok());
        Some(Self { old, new, seconds, message: message.to_owned() })
    }
}

impl Log {
    /// Returns nothing if there is no such log. Git keeps none for a branch that was made in a bare
    /// repository, for example.
    pub(crate) fn read(file: &Path) -> Option<Self> {
        let content = match read_if_there(file) {
            Ok(content) => content?,
            Err(error) => return Some(Self { problem: Some(error.to_string()), ..Self::default() }),
        };
        let mut log = Self::default();
        for line in content.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()) {
            match Entry::read(line) {
                Some(entry) => log.entries.push(entry),
                None => log.problem = Some(format!("{} has a line that the app doesn't understand", text(file))),
            }
        }
        Some(log)
    }

    /// Whether it starts with how the branch came to be. Git drops entries after some time.
    pub(crate) fn is_complete(&self) -> bool {
        self.entries.first().is_some_and(|entry| is_nothing(&entry.old))
    }

    /// Commits made here, and for a rebase the last one with the commit it was put on.
    pub(crate) fn made(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.entries.iter().filter_map(|entry| {
            let message = entry.message.as_str();
            let is_rebase = message.starts_with("rebase") || message.starts_with("pull");
            let onto = message.rsplit_once(" onto ").map(|(_, commit)| commit);
            let onto = onto.filter(|commit| is_rebase && id(commit.as_bytes()).is_some());
            let is_new = ["commit", "cherry-pick: ", "revert: ", "am: "].iter().any(|word| message.starts_with(word));
            // Then Git only went to a commit that was there already.
            let is_new = is_new && message != "cherry-pick: fast-forward";
            let is_merged =
                ["merge ", "pull"].iter().any(|word| message.starts_with(word)) && message.contains(": Merge made");
            // After a rebase without any commits, the branch is where it was put.
            let is_rebased = (is_rebase && message.contains("(pick)")) || onto.is_some_and(|onto| onto != entry.new);
            (is_new || is_merged || is_rebased).then_some((entry.new.as_str(), onto))
        })
    }

    /// Every commit it names.
    pub(crate) fn commits(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().flat_map(|entry| [entry.old.as_str(), &entry.new]).filter(|id| !is_nothing(id))
    }

    pub(crate) fn last_used(&self) -> Option<SystemTime> {
        self.entries.last()?.seconds.and_then(time)
    }
}

/// Reads a file, or returns nothing if there is none. One that can't be read is a problem, because it could
/// say something important.
pub(crate) fn read_if_there(file: &Path) -> io::Result<Option<Vec<u8>>> {
    if let Some(content) = read_file(file) {
        return Ok(Some(content));
    }
    match file.symlink_metadata() {
        // The folder that it would be in can be a file.
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => Ok(None),
        Err(error) => Err(error),
        Ok(_) => Err(io::Error::other(format!("{} can't be read", text(file)))),
    }
}

/// What Git writes where there was no commit.
pub(crate) fn is_nothing(id: &str) -> bool {
    id.bytes().all(|byte| byte == b'0')
}

/// A time that Git gives in seconds since 1970. It refuses any before that.
pub(crate) fn time(seconds: u64) -> Option<SystemTime> {
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
}

/// The name of a commit as Git writes it, if this is one. What is in a file could mean something else to Git.
pub(crate) fn id(name: &[u8]) -> Option<String> {
    let is_id = matches!(name.len(), 40 | 64) && name.iter().all(u8::is_ascii_hexdigit);
    is_id.then(|| String::from_utf8_lossy(name).to_ascii_lowercase())
}
