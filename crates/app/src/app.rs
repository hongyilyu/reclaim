//! Owns what the window shows: runs scans in the background, keeps the last good one, and does what the view asks for.

use std::{
    path::PathBuf,
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime},
};

use async_channel::{Receiver, TryRecvError};
use gpui_kit::{AppContext as _, Context, Entity, IntoElement, Render, Subscription, Window};
use reclaim_core::{Error, Kind, Options, Progress, scan};

use crate::{
    Checked, Event, Last, Now, Shown, View,
    store::{Done, Place, Store},
};

/// How often the view is drawn while a scan runs, and how soon its result is noticed.
const TICK: Duration = Duration::from_millis(100);
/// How long closing the window can take because of a scan. A program that it has asked something can need longer.
const PATIENCE: Duration = Duration::from_secs(2);

/// What to scan, and where to keep the result.
#[derive(Clone)]
pub struct Setup {
    /// What can be found.
    pub kinds: &'static [&'static dyn Kind],
    /// The folder to scan, or `None` for the whole disk that holds the home folder.
    pub folder: Option<PathBuf>,
    /// The user's home folder.
    pub home: PathBuf,
    /// The folder for the app's own data.
    pub data: PathBuf,
}

/// The content of the window, with this view in it.
pub struct App<V> {
    view: Entity<V>,
    shown: Shown,
    setup: Setup,
    store: Option<Store>,
    scanning: JoinHandle<()>,
    _events: Subscription,
}

impl<V: View> App<V> {
    /// Shows the last scan as soon as it is read, and starts a new one.
    pub fn new(setup: Setup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let place = Place { data: setup.data.clone(), folder: setup.folder.clone(), home: setup.home.clone() };
        let (store, results) = Store::start(place, setup.kinds);
        Self::listen(results, window, cx);
        let (now, scanning) = Self::scan(&setup, window, cx);
        let shown = Shown { last: None, now, trouble: None, home: setup.home.as_path().into() };
        let view = cx.new(|cx| V::new(shown.clone(), window, cx));
        let events = cx.subscribe_in(&view, window, |app, _, event, window, cx| app.on_event(*event, window, cx));
        // macOS ends the app without dropping anything.
        cx.on_app_quit(|app, _| {
            app.finish();
            async {}
        })
        .detach();
        Self { view, shown, setup, store: Some(store), scanning, _events: events }
    }

    /// Does what the user wants. Whatever a view can ask for besides this belongs here too.
    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match (event, &self.shown.now) {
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
                match result.try_recv() {
                    Ok(result) => break result,
                    Err(TryRecvError::Empty) => app.update(cx, |app, cx| app.view.update(cx, |_, cx| cx.notify()))?,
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

    fn scanned(&mut self, result: Result<Last, Ended>, window: &mut Window, cx: &mut Context<Self>) {
        self.shown.now = match result {
            Ok(last) => {
                let last = Arc::new(last);
                if let Some(store) = &self.store {
                    store.save(last.clone());
                }
                self.shown.last = Some(last);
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
            anyhow::Ok(())
        })
        .detach();
    }

    fn stored(&mut self, done: Done, window: &mut Window, cx: &mut Context<Self>) {
        self.shown.trouble = match done {
            Done::Read(Ok(last)) => {
                // A scan that ended before this is newer.
                self.shown.last = self.shown.last.take().or(last.map(Arc::new));
                None
            }
            Done::Read(Err(error)) => Some(format!("The last scan can't be shown, because {error}")),
            Done::Saved(Ok(())) => None,
            Done::Saved(Err(error)) => Some(format!("This scan isn't saved, because {error}")),
        };
        self.show(window, cx);
    }
}

impl<V> App<V> {
    /// Stops the scan, so that it removes its temporary files, and saves what isn't saved yet.
    fn finish(&mut self) {
        if let Now::Running(progress) = &self.shown.now {
            progress.cancel();
        }
        let until = Instant::now() + PATIENCE;
        while !self.scanning.is_finished() && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        self.store = None;
    }
}

impl<V> Drop for App<V> {
    fn drop(&mut self) {
        self.finish();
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
fn start(setup: &Setup, progress: &Arc<Progress>) -> (JoinHandle<()>, Receiver<Result<Last, Ended>>) {
    let (send, result) = async_channel::bounded(1);
    let threads = thread::available_parallelism().map_or(8, usize::from).min(16);
    let options = Options { folder: setup.folder.clone(), home: setup.home.clone(), threads };
    let (kinds, progress) = (setup.kinds, progress.clone());
    let work = move || {
        let result = scan(kinds, &options, &progress);
        let made = SystemTime::now();
        _ = send.send_blocking(match result {
            Ok(scan) => Checked::new(scan)
                .map(|scan| Last { scan, made })
                .map_err(|problem| Ended::Failed(format!("the scan is wrong: {problem}"))),
            Err(Error::Cancelled) => Err(Ended::Stopped),
            Err(error) => Err(Ended::Failed(error.to_string())),
        });
    };
    (thread::spawn(work), result)
}
