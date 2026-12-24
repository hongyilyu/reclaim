//! The app, with a way for `walk/walk.py` to ask what is on the screen. It is the same program otherwise.
//!
//! Each line on the standard input is a question, and each has an answer in one line of JSON:
//!
//! - `look` is answered with everything that has a name, and where it is.
//! - `name` gives every bubble a name, as for a screen reader. Without that a frame takes less time.
//! - `pause` is answered with the longest time in milliseconds that the main thread needed to react, since the last
//!   time this was asked. A thread asks it for a sign of life every 5 milliseconds.

use std::{
    cell::Cell,
    io::BufRead as _,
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
    let longest = Rc::new(Cell::new(Duration::ZERO));
    let (ask, asked) = async_channel::unbounded::<Instant>();
    thread::spawn(move || {
        while ask.send_blocking(Instant::now()).is_ok() {
            thread::sleep(Duration::from_millis(5));
        }
    });
    let noted = longest.clone();
    cx.spawn(async move |_| {
        while let Ok(asked) = asked.recv().await {
            noted.set(noted.get().max(asked.elapsed()));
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
                "pause" => json!(longest.take().as_secs_f64() * 1000.),
                _ => Value::Null,
            };
            println!("{answer}");
        }
    })
    .detach();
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
