//! The app, with a way for `walk/walk.py` to ask what is on the screen. It is the same program otherwise.
//!
//! Each line on the standard input is a question, and each has an answer in one line of JSON:
//!
//! - `look` is answered with everything that has a name, and where it is.
//! - `name` gives every bubble a name, as for a screen reader. Without that a frame takes less time.
//! - `pause` is answered with the longest time that the main thread needed to react since the last time this was asked,
//!   then with how long it ran in that time, and how long it was ready and had no processor. All are milliseconds. A
//!   thread asks it for a sign of life every 5 milliseconds.

use std::{
    array,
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
    let longest = Rc::new(Cell::new([Duration::ZERO; 3]));
    let (ask, asked) = async_channel::unbounded();
    thread::spawn(move || {
        loop {
            let before = ran_and_was_ready();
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
            if took > noted.get()[0] {
                let now = ran_and_was_ready();
                let [ran, ready] = array::from_fn(|at| now[at].saturating_sub(before[at]));
                noted.set([took, ran, ready]);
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
                "pause" => json!(longest.take().map(|time| time.as_secs_f64() * 1000.)),
                _ => Value::Null,
            };
            println!("{answer}");
        }
    })
    .detach();
}

/// How long the main thread has run so far, and how long it was ready and had no processor. Only Linux says that. It counts
/// what a thread runs only at each tick of its clock, and when the thread stops, so this can lack 10 milliseconds.
fn ran_and_was_ready() -> [Duration; 2] {
    let said = fs::read_to_string(format!("/proc/self/task/{}/schedstat", process::id())).unwrap_or_default();
    let mut times = said.split(' ').map_while(|time| time.parse().ok()).map(Duration::from_nanos);
    array::from_fn(|_| times.next().unwrap_or_default())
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
