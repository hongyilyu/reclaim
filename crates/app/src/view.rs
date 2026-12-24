//! The place where a view is plugged in.
//!
//! A view is everything in the window. The app gives it a [`Shown`] and does what it asks for with an [`Event`].
//! Everything else, such as scanning and saving, stays the same whichever view there is.
//!
//! To use another view, write a file with a type that implements [`View`], declare it in `lib.rs`, and name it in
//! `main.rs`. If it can ask for something new, add that to [`Event`], and do it in `App::on_event`.

use std::{path::Path, sync::Arc, time::SystemTime};

use gpui_kit::{Context, EventEmitter, Render, Window};
use reclaim_core::Progress;

use crate::Checked;

/// Everything in the window.
pub trait View: Render + EventEmitter<Event> {
    /// Makes the view, when the window opens.
    fn new(shown: Shown, window: &mut Window, cx: &mut Context<Self>) -> Self;

    /// Shows something newer. What is open stays open, as far as it is still there.
    ///
    /// While a scan runs, the numbers in its [`Progress`] change all the time. The app draws the view again for them,
    /// and doesn't call this.
    fn show(&mut self, shown: Shown, window: &mut Window, cx: &mut Context<Self>);
}

/// What the user wants.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// Scan again. Does nothing while a scan runs.
    Scan,
    /// Stop the scan that runs. The last good one stays.
    Stop,
}

/// What a view shows. It is shared and read-only.
#[derive(Clone, Debug)]
pub struct Shown {
    /// The last good scan. `None` until there is one.
    pub last: Option<Arc<Last>>,
    /// What happens in the background.
    pub now: Now,
    /// Why scans can't be saved, or why the saved one couldn't be read.
    pub trouble: Option<String>,
    /// The user's home folder, which a view can write as `~`.
    pub home: Arc<Path>,
}

/// A scan and when it was made. It answers what a selection frees, without the disk or the database.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Last {
    /// What was found.
    pub scan: Checked,
    /// When the scan ended.
    pub made: SystemTime,
}

/// The state of the scan in the background.
#[derive(Clone, Debug)]
pub enum Now {
    /// It runs, and [`Progress::is_cancelled`] says whether it was asked to stop.
    Running(Arc<Progress>),
    /// It ended, and [`Shown::last`] is what it found.
    Finished,
    /// The user stopped it. There is nothing new.
    Stopped,
    /// It didn't work, for this reason. There is nothing new.
    Failed(String),
}
