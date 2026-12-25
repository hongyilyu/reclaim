//! The app, with a way for `walk/walk.py` to ask what is on the screen. It is the same program otherwise.
//!
//! Each line on the standard input is a question, and each has an answer in one line of JSON:
//!
//! - `look` is answered with everything that has a name, and where it is.
//! - `name` gives every bubble a name, as for a screen reader. Without that a frame takes less time.
//! - `pause` is answered with the longest time that the main thread needed to react since the last time this was asked,
//!   then with how long it ran in that time, and how long it was ready and had no processor. All are milliseconds. The
//!   last number is how often it waited for the disk to read a piece of the program or of another file. A thread asks it
//!   for a sign of life every 5 milliseconds.

use std::{
    cell::Cell,
    fs,
    io::BufRead as _,
    process,
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

use clap::Parser as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, AsyncApp, test::TestQueryExt as _};
use reclaim_app::{Arguments, run};
use reclaim_screen::NamedBubbles;
use serde_json::{Value, json};

fn main() -> anyhow::Result<()> {
    run(Arguments::parse().setup()?, answer);
    Ok(())
}

fn answer(window: AnyWindowHandle, cx: &mut AsyncApp) {
    let longest = Rc::new(Cell::new((Duration::ZERO, Did::default())));
    let (ask, asked) = async_channel::unbounded();
    thread::spawn(move || {
        loop {
            let before = Did::so_far();
            if ask.send_blocking((Instant::now(), before)).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
    });
    let noted = longest.clone();
    cx.spawn(async move |_| {
        while let Ok((asked, before)) = asked.recv().await {
            let took = asked.elapsed();
            if took > noted.get().0 {
                noted.set((took, Did::so_far().since(before)));
            }
        }
    })
    .detach();

    let (send, questions) = async_channel::unbounded();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            _ = send.send_blocking(line);
        }
    });
    cx.spawn(async move |cx| {
        while let Ok(question) = questions.recv().await {
            let answer = match question.as_str() {
                "name" => cx.update(|cx| {
                    cx.set_global(NamedBubbles);
                    cx.refresh_windows();
                    Value::Null
                }),
                "look" => cx.update_window(window, |_, window, _| look(window)).unwrap_or_default(),
                "pause" => {
                    let (took, did) = longest.take();
                    let [took, ran, ready] = [took, did.ran, did.ready].map(|time| time.as_secs_f64() * 1000.);
                    json!([took, ran, ready, did.reads])
                }
                _ => Value::Null,
            };
            println!("{answer}");
        }
    })
    .detach();
}

/// What the main thread did.
#[derive(Clone, Copy, Default)]
struct Did {
    ran: Duration,
    /// It could have run, and had no processor.
    ready: Duration,
    /// How often it waited for the disk to read a piece of the program or of another file, which are its major page faults.
    reads: u64,
}

impl Did {
    /// Since it started. Only Linux says that. It counts what a thread runs only at each tick of its clock, and when the
    /// thread stops, so this can lack 10 milliseconds.
    fn so_far() -> Self {
        let said = |file| fs::read_to_string(format!("/proc/self/task/{}/{file}", process::id())).unwrap_or_default();
        let times = said("schedstat");
        let mut times = times.split(' ').map_while(|time| time.parse().ok()).map(Duration::from_nanos);
        let mut time = || times.next().unwrap_or_default();
        // The name of the thread comes before these, and can have anything in it. The tenth field after it is this one.
        let counts = said("stat");
        let reads = counts.rsplit(')').next().and_then(|counts| counts.split_whitespace().nth(9)?.parse().ok());
        Self { ran: time(), ready: time(), reads: reads.unwrap_or_default() }
    }

    fn since(self, before: Self) -> Self {
        Self {
            ran: self.ran.saturating_sub(before.ran),
            ready: self.ready.saturating_sub(before.ready),
            reads: self.reads.saturating_sub(before.reads),
        }
    }
}

fn look(window: &gpui_kit::Window) -> Value {
    let elements = window.elements();
    let named = elements.iter().filter(|element| element.label().is_some());
    named
        .map(|element| {
            let bounds = element.bounds();
            json!({
                "role": element.role().map(|role| format!("{role:?}").to_lowercase()),
                "label": element.label(),
                "id": element.path().last().map(ToString::to_string),
                "checked": element.checked(),
                "visible": element.visible(),
                // Not every control says so.
                "focused": element.try_focused().ok().flatten(),
                "x": f32::from(bounds.left()),
                "y": f32::from(bounds.top()),
                "width": f32::from(bounds.size.width),
                "height": f32::from(bounds.size.height),
            })
        })
        .collect()
}
