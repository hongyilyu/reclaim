//! The place where a view is plugged in.
//!
//! A view is everything in the window. The app gives it a [`Shown`] and does what it asks for with an [`Event`].
//! Everything else, such as scanning and saving, stays the same whichever view there is.
//!
//! To use another view, write a file with a type that implements [`View`], declare it in `lib.rs`, and make it the
//! [`Chosen`](crate::Chosen) one there. A crate that it needs goes into `Cargo.toml`. If it can ask for something new,
//! add that to [`Event`], and do it in `App::on_event`. What a kind can do with a part comes from the kind itself,
//! which has the name that the unit has.

use std::{path::PathBuf, sync::Arc, time::SystemTime};

use gpui_kit::{App, Context, EventEmitter, Render, Window};
use jiff::{Timestamp, tz::TimeZone};
use reclaim_core::{Kind, Progress};

use crate::Checked;

/// Everything in the window.
pub trait View: Render + EventEmitter<Event> {
    /// Prepares what the view needs from the app, such as fonts. This comes once, before the window opens.
    ///
    /// # Errors
    ///
    /// Fails if the view can't work without it. The app then says why and ends.
    fn init(_: &mut App) -> anyhow::Result<()> {
        Ok(())
    }

    /// Makes the view, when the window opens. These are the kinds that the app can find. It has nothing to show yet,
    /// and [`View::show`] comes right after this.
    fn new(kinds: &'static [&'static dyn Kind], window: &mut Window, cx: &mut Context<Self>) -> Self;

    /// Shows something newer. What is open stays open, as far as it is still there.
    ///
    /// This also comes without a new scan, such as when one starts, stops, fails or was saved. [`Scan::made`] says
    /// whether it is another one. An answer to an [`Event`] comes this way too, so it needs a place in [`Shown`].
    ///
    /// [`Scan::made`]: reclaim_core::Scan::made
    fn show(&mut self, shown: Shown, window: &mut Window, cx: &mut Context<Self>);

    /// The numbers in the [`Progress`] of the scan that runs can be different now. This comes several times a second.
    fn progressed(&mut self, cx: &mut Context<Self>);
}

/// What the user wants.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Event {
    /// Scan again. Does nothing while a scan runs.
    Scan,
    /// Stop the scan that runs. The last good one stays.
    Stop,
    /// Have this in [`Shown::remembered`] the next time the app opens. Only the view knows what it means.
    Remember(String),
    /// Show this file or folder where it is, in the file manager of the system.
    Reveal(PathBuf),
}

/// What a view shows. It is shared, and a view only reads it.
#[derive(Clone, Debug)]
pub struct Shown {
    /// The last good scan. `None` until there is one. It answers what a selection frees, without the disk or the
    /// database.
    pub last: Option<Checked>,
    /// Whether the last scan was looked for in the database. Until then nobody knows whether there is one, and nothing
    /// new comes into [`Shown::last`] either, because it can only replace what is known.
    pub has_read: bool,
    /// What the view wanted to remember last. It is there with [`Shown::has_read`], and a view can't change it before.
    pub remembered: Option<String>,
    /// What happens in the background.
    pub now: Now,
    /// Why scans can't be saved, or why the saved one couldn't be read.
    pub trouble: Option<String>,
    /// Why what the view wanted to remember can't be saved.
    pub forgets: Option<String>,
}

/// The state of the scan in the background.
#[derive(Clone, Debug)]
pub enum Now {
    /// It runs, and [`Progress::text`] says how far it is.
    Running(Arc<Progress>),
    /// It ended, and [`Shown::last`] is what it found.
    Finished,
    /// The user stopped it. There is nothing new.
    Stopped,
    /// It didn't work, for this reason. There is nothing new.
    Failed(String),
}

/// A time where the user is. A file can say that it is from a time that no calendar has, and then this says nothing.
pub(crate) fn date(time: SystemTime, format: &str) -> Option<String> {
    let time = Timestamp::try_from(time).ok()?.to_zoned_datetime(TimeZone::system());
    Some(time.strftime(format).to_string())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_time_without_a_date_is_left_out() {
        let year = |time| date(time, "%Y");
        assert_eq!(year(SystemTime::UNIX_EPOCH - Duration::from_secs(400 * 86_400)).as_deref(), Some("1968"));
        assert_eq!(SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(1 << 60)).and_then(year), None);
    }
}
