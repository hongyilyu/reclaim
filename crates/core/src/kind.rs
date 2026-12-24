use std::{
    borrow::Cow,
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::SystemTime,
};

use serde::{Deserialize, Serialize};

use crate::{Progress, changes_terminal, grouped};

/// A type of unit, such as Git projects. Each kind is one file and one entry in the list of kinds.
///
/// A kind says what things are and which folders belong to them. Sizes, sharing, display and
/// running actions are the same for all kinds, so a kind has no part in them.
pub trait Kind: Sync {
    /// The name shown for this kind. It identifies the kind in stored scans, so don't change it.
    fn name(&self) -> &'static str;

    /// How to talk about its units.
    fn words(&self) -> Words;

    /// Names of files and folders to look for on the whole disk. [`Disk::named`] says where they are.
    fn looks_for(&self) -> Vec<&'static str> {
        Vec::new()
    }

    /// Finds every unit of this kind, with its parts. Reads the disk and never changes it.
    fn find(&self, disk: &Disk) -> Vec<Unit>;

    /// Whether the user can clear anything of this kind. If not, nothing says what that would free.
    fn can_be_cleared(&self) -> bool {
        true
    }

    /// What the user can do with the selected parts. The parts can come from a stored scan, so this
    /// doesn't look at the disk.
    fn actions(&self, _selected: &[Part]) -> Vec<Action> {
        Vec::new()
    }

    /// The exact changes an action would make, worked out from the disk as it is now. This is asked
    /// for the preview, and again just before each part is changed.
    ///
    /// A kind returns steps and never carries one out.
    fn steps(&self, _action: &Action, _selected: &[Part]) -> Vec<Step> {
        Vec::new()
    }
}

/// How to talk about the units of a kind. A kind brings these itself, so that what shows them doesn't have
/// to know any kind.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Words {
    /// One unit and several, such as "project" and "projects".
    pub unit: Noun,
    /// What stands above the shares of an opened unit, such as "Of project". There is little room for it, so it is
    /// "Of app" for an application, although nothing else says "app" for one.
    pub share_of: &'static str,
    /// What it means that a part is suggested. `None` if this kind never suggests anything.
    pub suggested: Option<&'static str>,
    /// Why something is the user's call.
    pub your_call: &'static str,
    /// What the parts that grow back are called, such as "Build output".
    pub grows_back: &'static str,
    /// When they grow back.
    pub grows_back_when: &'static str,
}

/// A word for one thing and for several.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[expect(missing_docs, reason = "the names say it")]
pub struct Noun {
    pub one: Cow<'static, str>,
    pub many: Cow<'static, str>,
}

impl Noun {
    /// Puts the two together.
    #[must_use]
    pub const fn new(one: &'static str, many: &'static str) -> Self {
        Self { one: Cow::Borrowed(one), many: Cow::Borrowed(many) }
    }

    /// A number with its word, such as "7 branches" or "1,500 branches".
    #[must_use]
    pub fn count(&self, count: u64) -> String {
        format!("{} {}", grouped(count), if count == 1 { &self.one } else { &self.many })
    }
}

/// The smallest thing a user should have to care about, such as one Git project.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Unit {
    /// Identifies the unit within its kind, and stays the same between scans.
    pub key: String,
    /// The name to show.
    pub name: String,
    /// Where the user would go to look at it, if that is a single place.
    #[serde(with = "crate::saved")]
    pub place: Option<PathBuf>,
    /// Everything the unit is made of. A unit that claims nothing on the scanned disk is left out.
    pub parts: Vec<Part>,
}

/// Something inside a unit that is listed in its detail view, such as a worktree.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Part {
    /// Identifies the part within its unit, and stays the same between scans.
    pub key: String,
    /// The name to show.
    pub name: String,
    /// What it is, such as "worktree" and "worktrees".
    pub what: Noun,
    /// What shows that it belongs to the unit, such as "named like the program". `None` if that is clear.
    pub evidence: Option<String>,
    /// Who comes first when several parts hold the same bytes or claim the same folder.
    pub rank: Rank,
    /// The folders this part claims, or single files, such as a program. Anything inside them that
    /// another part claims belongs to that part. A branch claims nothing, so this can be empty.
    #[serde(with = "crate::saved")]
    pub paths: Vec<PathBuf>,
    /// When someone last worked with it, such as the last commit or the last edit. Each kind says what it
    /// takes this from. `None` means that it isn't known, and never that nobody used it. It can be in the
    /// future or before 1970, because a clock can be wrong, and age proves nothing about the finding.
    #[serde(with = "crate::saved")]
    pub last_used: Option<SystemTime>,
    /// What is known about clearing it.
    pub finding: Option<Finding>,
}

impl Part {
    /// The name with the evidence, such as "Data, named like the program".
    #[must_use]
    pub fn title(&self) -> String {
        let evidence = self.evidence.iter().map(|evidence| format!(", {evidence}"));
        format!("{}{}", self.name, evidence.collect::<String>())
    }
}

/// The order in which parts get bytes that several of them hold. A kind that fits none of these adds
/// its own here.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Rank {
    /// A package cache.
    Cache,
    /// A project.
    Project,
    /// An application.
    Application,
}

/// What is known about clearing a part.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Finding {
    /// The app has proof that the work is finished. The reasons say which.
    Suggested(Vec<String>),
    /// The app can't prove that, so the user decides. The reasons say what is known.
    YourCall(Vec<String>),
    /// A tool recreates it when it needs it, such as a cache or build output.
    GrowsBack,
}

/// Something a user can do with what they selected. It names no kind, because the core can offer one
/// too, for large folders.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Action {
    /// Identifies the action among those of whatever offers it.
    pub key: String,
    /// The name to show.
    pub name: String,
}

/// One exact change an action would make. The shared runner shows every step and asks before it
/// makes any of them. That runner doesn't exist yet, so nothing carries out a step today.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Step {
    /// Remove a folder and everything in it.
    RemoveFolder(PathBuf),
}

/// Something the user should know about a scan that did finish.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Warning {
    /// What it is about, if that is a single place.
    #[serde(with = "crate::saved")]
    pub path: Option<PathBuf>,
    /// What happened, and what it means for the result.
    pub message: String,
}

/// What a kind can ask and say while it looks for units.
pub struct Disk<'a> {
    pub(crate) home: PathBuf,
    pub(crate) named: HashMap<&'static str, Vec<PathBuf>>,
    pub(crate) progress: &'a Progress,
    pub(crate) set_apart: Mutex<Vec<PathBuf>>,
    pub(crate) kept_whole: Mutex<Vec<PathBuf>>,
    pub(crate) warnings: Mutex<Vec<Warning>>,
    pub(crate) threads: usize,
}

impl Disk<'_> {
    /// The user's home folder, without symbolic links in its path.
    #[must_use]
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Every file and folder with this name, in order. The kind must list the name in
    /// [`Kind::looks_for`].
    #[must_use]
    pub fn named(&self, name: &str) -> &[PathBuf] {
        debug_assert!(self.named.contains_key(name), "no kind looks for {name}");
        self.named.get(name).map_or(&[], Vec::as_slice)
    }

    /// Takes a folder out of whatever claims the folders around it. If no part claims it, nothing owns
    /// it, and it can be a large folder.
    pub fn set_apart(&self, folder: PathBuf) {
        self.set_apart.lock().unwrap_or_else(PoisonError::into_inner).push(folder);
    }

    /// Says that only a tool knows the names inside this folder. If it is large and no part claims it,
    /// the row is about all of it, and never about something inside.
    pub fn keep_whole(&self, folder: PathBuf) {
        self.kept_whole.lock().unwrap_or_else(PoisonError::into_inner).push(folder);
    }

    /// Adds a warning to the result, on one line and only once.
    pub fn warn(&self, path: Option<&Path>, message: &str) {
        let message = message.replace(changes_terminal, " ");
        let warning = Warning { path: path.map(Path::to_path_buf), message };
        let mut warnings = self.warnings.lock().unwrap_or_else(PoisonError::into_inner);
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    }

    /// Says what the scan is doing while `work` runs, for the user who waits. A kind only needs this for
    /// something that can take long for a reason of its own, such as asking another computer.
    pub fn doing<T>(&self, what: &str, work: impl FnOnce() -> T) -> T {
        self.progress.during(what, work)
    }

    /// A folder for temporary files, the same each time. It goes when the kind is done, or before if nobody waits for a
    /// stopped scan. Then whatever still works in there fails. Only the kind may write there. A program that it starts
    /// could go on and keep the folder.
    ///
    /// # Errors
    ///
    /// Fails if there can't be one, and after a stop.
    pub fn temporary_folder(&self) -> io::Result<PathBuf> {
        self.progress.temporary_folder()
    }

    /// How many threads the scan has. A kind with threads of its own should have no more.
    #[must_use]
    pub fn threads(&self) -> usize {
        self.threads
    }

    /// Whether the user stopped the scan. A kind with a lot to do should then return early.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.progress.is_cancelled()
    }
}
