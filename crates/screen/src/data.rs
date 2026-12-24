//! Everything that goes into the screen and everything that comes out of it.
//!
//! The app hands over a [`Disk`], the [`News`] about its scans, and something that [`Answers`] what a selection frees.
//! The screen reports what the user wants as an [`Event`]. It never adds up what a selection frees, never works out a
//! step, and never removes anything.
//!
//! # Limits
//!
//! - Keys are unique: no two sections have the same, no two units of a section, and no two parts of a unit. They don't
//!   contain the character with the number 0.
//! - No size is bigger than [`BIGGEST`], and all sizes of a disk together fit into 64 bits. A plan has at least one
//!   step, and a run has one progress for each of them. The screen checks this where the data comes in, so that a
//!   mistake somewhere else can't stop it.
//! - A selection without parts is for a whole large folder. There is no recovery file for one, so the screen drops one
//!   that comes with its plan.

use std::path::PathBuf;

use gpui_kit::SharedString;

/// The biggest size there can be, in bytes. It is about a million GB, more than anybody's own disk has. The screen cuts
/// bigger ones down to this. Some network file systems say that they are bigger, and then their free space isn't true
/// either.
pub const BIGGEST: u64 = 1 << 50;

/// What takes the space on a disk.
///
/// Space that no unit accounts for isn't part of this. The screen works it out, so what it shows always adds up to
/// the size of the disk.
#[derive(Clone, Debug, PartialEq)]
pub struct Disk {
    /// What the user calls this computer, such as "This laptop", or the name of the folder.
    pub name: SharedString,
    /// Whether all of the disk was scanned. If it was only one folder, the ring and every share are about that folder,
    /// and nothing says what else is on the disk. `size` and `free` are those of the disk all the same.
    pub is_whole_disk: bool,
    /// How big the disk is, in bytes.
    pub size: u64,
    /// What can still be filled, in bytes.
    pub free: u64,
    /// The kinds and everything else, in the order they have on the ring.
    pub sections: Vec<Section>,
    /// Folders the scan couldn't read.
    pub unreadable: Vec<Unreadable>,
    /// What else the user should know about the scan. The screen adds one itself if the files and the free space add up
    /// to more than the disk, unless the size of the disk is above [`BIGGEST`].
    pub warnings: Vec<Warning>,
    /// The user's home folder, which paths show as `~`.
    pub home: PathBuf,
}

/// What the app says about its scans. The screen shows it at the bottom of the window, with a button that starts a scan
/// or stops the one that runs.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct News {
    /// Which scan is on the screen, such as "Scanned on 24 December 2026 at 10:12".
    pub about: SharedString,
    /// How far the scan is that runs. `None` if none does.
    pub scanning: Option<SharedString>,
    /// What went wrong, each in whole sentences.
    pub problems: Vec<SharedString>,
}

/// A stretch of the ring with its own name and color. It is a kind of unit, or everything else.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// Identifies the section, and stays the same between scans.
    pub key: SharedString,
    /// The name to show, such as "Projects".
    pub name: SharedString,
    /// Its color.
    pub hue: Hue,
    /// How to talk about its units.
    pub words: Words,
    /// Its units, in any order.
    pub units: Vec<Unit>,
}

/// The colors a section can have. Each has a light and a dark version. Gray is for everything else.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(missing_docs, reason = "the names say it")]
pub enum Hue {
    Blue,
    Pink,
    Amber,
    Teal,
    Violet,
    Gray,
}

/// How to talk about the units of a section and their parts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    /// One unit and several, such as "project" and "projects".
    pub unit: Noun,
    /// The heading above shares of an opened unit, such as "Of project".
    pub share_of: SharedString,
    /// What it means that a part is suggested. `None` if this kind never suggests anything.
    pub suggested: Option<SharedString>,
    /// Why something is the user's call.
    pub your_call: SharedString,
    /// What the parts that grow back are called, such as "Build output".
    pub grows_back: SharedString,
    /// When they grow back.
    pub grows_back_when: SharedString,
}

/// The singular and plural of a word.
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
#[expect(missing_docs, reason = "the names say it")]
pub struct Noun {
    pub one: SharedString,
    pub many: SharedString,
}

/// The smallest thing a user should have to care about, such as one Git project.
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    /// Identifies the unit within its section, and stays the same between scans.
    pub key: SharedString,
    /// The name to show. It can hold any character. The screen writes those that would hide or reorder text as their
    /// number. A name that isn't text has to be turned into text so that no other name looks the same.
    ///
    /// For a large file or folder with a place, the screen makes a name out of the place instead, because others often
    /// have the same name.
    pub name: SharedString,
    /// Where the user would go to look at it, if that is a single place.
    pub place: Option<PathBuf>,
    /// What it is made of.
    pub contents: Contents,
}

/// What a unit is made of.
#[derive(Clone, Debug, PartialEq)]
pub enum Contents {
    /// Parts, such as worktrees or caches.
    Parts(Vec<Part>),
    /// One large file that no kind claims.
    File {
        /// How big it is, in bytes.
        size: u64,
        /// What is known about it, such as when it was last opened.
        note: Option<SharedString>,
    },
    /// One large folder that no kind claims.
    Folder {
        /// How big it is, in bytes.
        size: u64,
        /// What is known about it, such as when it was last changed.
        note: Option<SharedString>,
    },
    /// Everything else that no kind claims and that is too small to show on its own.
    SmallFiles {
        /// How big they are together, in bytes.
        size: u64,
    },
}

/// Something inside a unit, such as a worktree.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Identifies the part within its unit, and stays the same between scans.
    pub key: SharedString,
    /// The name to show. It can hold anything a file name can.
    pub name: SharedString,
    /// What it is, such as "worktree" and "worktrees".
    pub what: Noun,
    /// The heading above parts like this one, when its group also has other parts.
    pub heading: SharedString,
    /// How many bytes it owns. `None` if it has no size, as a branch does.
    pub size: Option<u64>,
    /// What is known about clearing it. `None` if it stays.
    pub finding: Option<Finding>,
    /// Something else to know, such as how much of it other units still use.
    pub note: Option<SharedString>,
    /// The folders and files it is made of.
    pub paths: Vec<PathBuf>,
}

/// What is known about clearing a part.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Finding {
    /// The app has proof that the work is finished. The reasons say which.
    Suggested(Vec<SharedString>),
    /// The app can't prove that, so the user decides. The reasons say what is known.
    YourCall(Vec<SharedString>),
    /// A tool recreates it when it needs it.
    GrowsBack,
}

/// A folder the scan couldn't read, or couldn't read all of.
#[derive(Clone, Debug, Eq, PartialEq)]
#[expect(missing_docs, reason = "the names say it")]
pub struct Unreadable {
    pub path: PathBuf,
    pub reason: SharedString,
}

/// Something the user should know about a scan that did finish.
#[derive(Clone, Debug, Eq, PartialEq)]
#[expect(missing_docs, reason = "the names say it")]
pub struct Warning {
    pub path: Option<PathBuf>,
    pub message: SharedString,
}

/// Names one unit on the whole disk.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct UnitId {
    /// [`Section::key`].
    pub section: SharedString,
    /// [`Unit::key`].
    pub unit: SharedString,
}

/// Some parts of one unit, or a large folder as a whole.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Selection {
    /// The unit.
    pub unit: UnitId,
    /// [`Part::key`] of each part, in the order the screen lists them. Empty for a large folder, which has none.
    pub parts: Vec<SharedString>,
}

impl Selection {
    /// Whether this is a large folder as a whole.
    #[must_use]
    pub fn is_whole_folder(&self) -> bool {
        self.parts.is_empty()
    }
}

/// What clearing something frees, in bytes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Freed {
    /// This much is certain.
    pub at_least: u64,
    /// The same, with bytes that something else may use too.
    pub at_most: u64,
}

/// Questions the screen asks while the user selects. They have to be answered at once, so an answer comes from what
/// is already known and doesn't look at the disk.
///
/// The screen only asks about parts and large folders. Large files, small files and space that couldn't be read can
/// only be viewed.
pub trait Answers {
    /// What clearing all of these parts together frees. That isn't the sum of clearing each alone.
    fn frees(&self, selection: &Selection) -> Freed;

    /// What the user can do with all of these parts together. A part with no actions of its own can't be selected.
    fn actions(&self, selection: &Selection) -> Vec<Action>;
}

/// Something a user can do with the parts they selected.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Action {
    /// Identifies the action within its section.
    pub key: SharedString,
    /// The name to show, such as "Delete 7 branches".
    pub name: SharedString,
    /// Whether it can be picked.
    pub offer: Offer,
}

/// Whether the user can pick an action.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Offer {
    /// It can be picked. It would free this much, as far as is known before the exact steps are worked out.
    Frees(Freed),
    /// Something is in the way. The reason says what.
    Blocked(SharedString),
}

/// What the user wants.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The user picked another view. Start with it the next time the app opens.
    ViewChanged(View),
    /// The user picked an action. Work out its exact steps and pass them to `Screen::show_plan`.
    ///
    /// The same can come again with another id, because newer data makes the screen ask again about the plan that the
    /// user looks at. Nothing can be confirmed until that is answered. The plan stays if the answer is the same in
    /// everything, so work it out from what is on the disk now, and give the recovery file the same path again.
    Prepare(Request),
    /// The user confirmed. Carry the plan out and pass each change to `Screen::show_run`. This is sent once for
    /// each confirmation. Show newer data once the disk has changed.
    Run(Confirmed),
    /// The user wants to see this file or folder where it is.
    Reveal(PathBuf),
    /// Scan the disk again, and show what is found.
    Scan,
    /// Stop the scan that runs.
    Stop,
}

/// The two ways to look at a disk.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[expect(missing_docs, reason = "the names say it")]
pub enum View {
    #[default]
    Bubbles,
    List,
}

/// An action the user picked for a selection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Request {
    /// Tells this request from every other one.
    pub id: RequestId,
    /// What it applies to.
    pub selection: Selection,
    /// The action.
    pub action: Action,
}

/// Tells one [`Request`] from another.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RequestId(pub(crate) u64);

/// Everything the user sees before they confirm.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// What all the steps free together.
    pub frees: Freed,
    /// Each change, in the order it is made. Writing the recovery file isn't one of them.
    pub steps: Vec<Step>,
    /// The recovery file, if this action offers one. It is on until the user turns it off.
    pub recovery: Option<Recovery>,
    /// The user's own work that can't be brought back, and what else goes for good. With an empty list, the screen says
    /// that nothing here is work that exists only on this disk, so it has to be complete.
    pub losses: Vec<Loss>,
}

/// One exact change.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Step {
    /// What happens, such as "Remove the folder".
    pub what: SharedString,
    /// What it happens to.
    pub target: Target,
    /// What it frees, if anything.
    pub frees: Option<Freed>,
}

/// What a step happens to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Target {
    /// A folder or a file.
    Path(PathBuf),
    /// Something with a name, such as a branch.
    Named(SharedString),
}

/// The file that can undo an action.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Recovery {
    /// Where it is written.
    pub path: PathBuf,
    /// About how big it will be, in bytes.
    pub size: u64,
    /// What it holds.
    pub holds: SharedString,
}

/// Something that is gone afterwards.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Loss {
    /// What is lost, such as "3 commits in `sync-engine`".
    pub what: SharedString,
    /// Each thing by name, such as every commit or file.
    pub names: Vec<SharedString>,
    /// Whether the recovery file brings it back. Such a loss is only shown when the recovery file is off.
    pub recoverable: bool,
}

/// A plan the user confirmed, exactly as they saw it.
#[derive(Clone, Debug, PartialEq)]
pub struct Confirmed {
    /// What the user asked for.
    pub request: Request,
    /// The plan that was on the screen.
    pub plan: Plan,
    /// Whether to write the recovery file first.
    pub write_recovery: bool,
}

/// How far a confirmed plan has come. [`Confirmed::start`] makes the first one.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// The request it belongs to. The screen ignores a run for any other, and one with too few or too many steps.
    pub request: RequestId,
    /// What became of writing the recovery file, if it was asked for. It is written before the first step.
    pub recovery: Option<Progress>,
    /// What became of each step of the plan, in the same order.
    pub steps: Vec<Progress>,
    /// Set once nothing more will happen.
    pub result: Option<RunResult>,
}

/// What became of a step.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Progress {
    /// It hasn't started.
    Waiting,
    /// It is being carried out.
    Now,
    /// It worked.
    Done,
    /// It was left out, because something changed or is in use. The reason says what.
    Skipped(SharedString),
    /// It didn't work. The reason says why.
    Failed(SharedString),
    /// An earlier step failed, so this one never started.
    NotReached,
}

/// What a finished run achieved.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RunResult {
    /// What was freed, in bytes.
    pub freed: Freed,
    /// What can be filled now, in bytes, asked after the last step. The newer data can come before or after this.
    pub free: u64,
    /// The command that brings back what the recovery file holds, exactly as it has to be typed, so with quotes where a
    /// shell needs them. `None` if there is no recovery file, or no command.
    pub restore: Option<SharedString>,
}

impl Confirmed {
    /// The run before its first step.
    #[must_use]
    pub fn start(&self) -> Run {
        Run {
            request: self.request.id,
            recovery: self.write_recovery.then_some(Progress::Waiting),
            steps: vec![Progress::Waiting; self.plan.steps.len()],
            result: None,
        }
    }
}

impl Unit {
    /// How many bytes it owns.
    #[must_use]
    pub fn size(&self) -> u64 {
        match &self.contents {
            Contents::Parts(parts) => parts.iter().filter_map(|part| part.size).sum(),
            Contents::File { size, .. } | Contents::Folder { size, .. } | Contents::SmallFiles { size } => *size,
        }
    }

    /// Its parts, if it has any.
    #[must_use]
    pub fn parts(&self) -> &[Part] {
        match &self.contents {
            Contents::Parts(parts) => parts,
            _ => &[],
        }
    }

    /// How many bytes of it are suggested.
    #[must_use]
    pub fn suggested(&self) -> u64 {
        let suggested = |part: &&Part| matches!(part.finding, Some(Finding::Suggested(_)));
        self.parts().iter().filter(suggested).filter_map(|part| part.size).sum()
    }
}
