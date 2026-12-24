//! Owns what the window shows: runs scans in the background, keeps the last good one, and does what the view asks for.

use std::{
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use async_channel::{Receiver, TryRecvError};
use gpui_kit::{AppContext as _, Context, Entity, IntoElement, Render, Subscription, Window};
use reclaim_core::{Error, Options, Progress, scan, threads};

use crate::{
    Checked, Event, Now, Setup, Shown, View,
    store::{Done, Saved, Store},
};

/// How often the view says how far a scan is, and how soon its result is noticed.
const TICK: Duration = Duration::from_millis(100);
/// How long closing the window can take because of a scan.
const PATIENCE: Duration = Duration::from_secs(2);

/// The content of the window, with this view in it.
pub struct App<V> {
    view: Entity<V>,
    shown: Shown,
    setup: Setup,
    store: Store,
    scanning: JoinHandle<()>,
    _events: Subscription,
}

impl<V: View> App<V> {
    /// Shows the last scan as soon as it is read, and starts a new one.
    pub fn new(setup: Setup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (store, results) = Store::start(setup.clone());
        Self::listen(results, window, cx);
        let (now, scanning) = Self::scan(&setup, window, cx);
        let shown = Shown { last: None, has_read: false, remembered: None, now, trouble: None, forgets: None };
        let view = cx.new(|cx| V::new(setup.kinds, window, cx));
        let events = cx.subscribe_in(&view, window, |app, _, event, window, cx| app.on_event(event, window, cx));
        let app = Self { view, shown, setup, store, scanning, _events: events };
        app.show(window, cx);
        app
    }

    /// Does what the user wants. Whatever a view can ask for besides this belongs here too.
    ///
    /// A scan that was stopped counts as running until its result is here. So there is never more than one, and a
    /// result can't be from another.
    fn on_event(&mut self, event: &Event, window: &mut Window, cx: &mut Context<Self>) {
        match (event, &self.shown.now) {
            (Event::Remember(what), _) => {
                self.shown.remembered = Some(what.clone());
                return self.store.remember(what.clone());
            }
            (Event::Reveal(path), _) => return cx.reveal_path(path),
            (Event::Stop, Now::Running(progress)) => progress.cancel(),
            (Event::Stop, _) | (Event::Scan, Now::Running(_)) => return,
            (Event::Scan, _) => (self.shown.now, self.scanning) = Self::scan(&self.setup, window, cx),
        }
        self.show(window, cx);
    }

    fn show(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.view.update(cx, |view, cx| view.show(self.shown.clone(), window, cx));
    }

    /// Starts a scan, and has its numbers and its result shown.
    fn scan(setup: &Setup, window: &Window, cx: &Context<Self>) -> (Now, JoinHandle<()>) {
        let progress = Arc::new(Progress::default());
        let (thread, result) = start(setup, &progress);
        cx.spawn_in(window, async move |app, cx| {
            let result = loop {
                cx.background_executor().timer(TICK).await;
                let tell = |app: &mut Self, cx: &mut Context<Self>| {
                    app.view.update(cx, V::progressed);
                    app.shown.has_read
                };
                if !app.update(cx, tell)? {
                    continue;
                }
                match result.try_recv() {
                    Ok(result) => break result,
                    Err(TryRecvError::Empty) => {}
                    Err(TryRecvError::Closed) => {
                        break Err(Ended::Failed("something went wrong in the app".to_owned()));
                    }
                }
            };
            app.update_in(cx, |app, window, cx| app.scanned(result, window, cx))
        })
        .detach();
        (Now::Running(progress), thread)
    }

    fn scanned(&mut self, result: Result<Checked, Ended>, window: &mut Window, cx: &mut Context<Self>) {
        self.shown.now = match result {
            Ok(scan) if !scan.has_something() && self.shown.last.as_ref().is_some_and(Checked::has_something) => {
                let what = "nothing that reclaim knows is left here";
                Now::Failed(format!("{what}. Check that every drive is connected, and that you can read the folders"))
            }
            Ok(scan) => {
                // The database can have a better one that this window doesn't know. Another copy can have saved it,
                // or it couldn't be read.
                if scan.has_something() {
                    self.store.save(scan.clone());
                }
                self.shown.last = Some(scan);
                Now::Finished
            }
            Err(Ended::Stopped) => Now::Stopped,
            Err(Ended::Failed(reason)) => Now::Failed(reason),
        };
        self.show(window, cx);
    }

    fn listen(results: Receiver<Done>, window: &Window, cx: &Context<Self>) {
        cx.spawn_in(window, async move |app, cx| {
            while let Ok(done) = results.recv().await {
                app.update_in(cx, |app, window, cx| app.stored(done, window, cx))?;
            }
            // Only a mistake ends the thread before the window is gone. Scans can be shown all the same.
            app.update_in(cx, |app, window, cx| {
                app.shown.has_read = true;
                app.shown.trouble =
                    Some("Scans aren't saved anymore, because something went wrong in the app".to_owned());
                app.show(window, cx);
            })
        })
        .detach();
    }

    fn stored(&mut self, done: Done, window: &mut Window, cx: &mut Context<Self>) {
        let shown = &mut self.shown;
        let unreadable = |error| Some(format!("The last scan can't be shown, because {error}"));
        match done {
            Done::Read(Ok(Saved { last, remembered })) => {
                shown.remembered = remembered;
                match last {
                    Ok(last) => (shown.last, shown.trouble) = (last, None),
                    Err(error) => shown.trouble = unreadable(error),
                }
            }
            Done::Read(Err(error)) => shown.trouble = unreadable(error),
            Done::Saved(saved) => {
                shown.trouble = saved.err().map(|error| format!("This scan isn't saved, because {error}"));
            }
            Done::Remembered(saved) => {
                let forgets =
                    |error| format!("What you picked is forgotten once the window is closed, because {error}");
                shown.forgets = saved.err().map(forgets);
            }
        }
        self.shown.has_read = true;
        self.show(window, cx);
    }
}

/// Comes when the window closes, and also when the app ends with the window open, as on macOS.
impl<V> Drop for App<V> {
    /// Stops the scan, and waits for what isn't saved yet.
    fn drop(&mut self) {
        if let Now::Running(progress) = &self.shown.now {
            progress.cancel();
            let until = Instant::now() + PATIENCE;
            while !self.scanning.is_finished() && Instant::now() < until {
                thread::sleep(Duration::from_millis(5));
            }
            // A program that the scan asked something can take longer, and nobody would remove its files after this.
            progress.abandon();
        }
        self.store.finish();
    }
}

impl<V: View> Render for App<V> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.view.clone()
    }
}

/// Why a scan has no result.
enum Ended {
    Stopped,
    Failed(String),
}

/// Scans on a thread of its own. If that thread dies, there is no answer.
fn start(setup: &Setup, progress: &Arc<Progress>) -> (JoinHandle<()>, Receiver<Result<Checked, Ended>>) {
    let (send, result) = async_channel::bounded(1);
    let options = Options { folder: setup.folder.clone(), home: setup.home.clone(), threads: threads() };
    let (kinds, progress) = (setup.kinds, progress.clone());
    let work = move || {
        // The window comes first. What this thread starts gets the same priority. On macOS this would be for all of the app.
        #[cfg(target_os = "linux")]
        let _ = rustix::process::nice(10);
        _ = send.send_blocking(match scan(kinds, &options, &progress) {
            Ok(scan) => Checked::new(scan).map_err(|problem| Ended::Failed(format!("the scan is wrong: {problem}"))),
            Err(Error::Cancelled) => Err(Ended::Stopped),
            Err(error) => Err(Ended::Failed(error.to_string())),
        });
    };
    (thread::spawn(work), result)
}
