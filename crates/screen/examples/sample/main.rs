//! Opens the screen on a made-up disk. Removing something only changes that disk in memory.
//!
//! `cargo run --example sample -- --help` tells more.

mod disks;
mod pretend;

use std::{error::Error, fmt::Display, rc::Rc, time::Duration};

use gpui_kit::{
    AnyWindowHandle, AppContext as _, AsyncApp, Bounds, Context, Entity, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, Styled as _, Subscription, Window, WindowBounds, WindowOptions,
    base::{ReduceMotionPreference, Root, set_reduce_motion_preference},
    div, px, size,
    test::TestQueryExt as _,
};
use reclaim_screen::{
    Appearance, NamedBubbles, SMALLEST, Screen,
    data::{Confirmed, Event, News, Run, View},
};

use crate::{
    disks::{DISKS, MadeUp, Sample},
    pretend::Job,
};

const HELP: &str = "\
Opens the screen on a made-up disk. Nothing here can remove a real file.

cargo run --example sample -- [DISK] [--list] [--light | --dark] [--still] [--answer]

  DISK             which disk to show
  --list           start with the list instead of the bubbles
  --light, --dark  don't follow the colors of the system
  --still          reduce motion
  --answer         answer each line on the standard input with everything on the screen, for walk.py

F5 brings newer data, and so does \"Scan again\". It is prepared for the disks big and crowd. For the others, for every
other F5 and after a removal it is the same data again. While something is being removed, both do nothing.
F8 prints how many frames were drawn. Everything the screen asks for is printed too.
";

struct Options {
    disk: MadeUp,
    view: View,
    appearance: Appearance,
    is_still: bool,
    answers: bool,
}

impl Options {
    /// `None` if the user only wants to know how to use it.
    fn parse(args: impl Iterator<Item = String>) -> Result<Option<Self>, String> {
        let mut options = Self {
            disk: DISKS[0].1,
            view: View::Bubbles,
            appearance: Appearance::System,
            is_still: false,
            answers: false,
        };
        for arg in args {
            match arg.as_str() {
                "--help" | "-h" => return Ok(None),
                "--list" => options.view = View::List,
                "--light" => options.appearance = Appearance::Light,
                "--dark" => options.appearance = Appearance::Dark,
                "--still" => options.is_still = true,
                "--answer" => options.answers = true,
                name => {
                    let disk = DISKS.iter().find(|(disk, _)| *disk == name);
                    let (_, disk) =
                        disk.ok_or_else(|| format!("unknown argument {name}. The disks are {}", disk_names()))?;
                    options.disk = *disk;
                }
            }
        }
        Ok(Some(options))
    }
}

fn disk_names() -> String {
    DISKS.map(|(name, _)| name).join(", ")
}

fn main() -> Result<(), Box<dyn Error>> {
    let Some(options) = Options::parse(std::env::args().skip(1))? else {
        println!("{HELP}\nThe disks are {}.", disk_names());
        return Ok(());
    };
    // Without a display GPUI reports success and shows nothing.
    let is_set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    if cfg!(target_os = "linux") && !is_set("DISPLAY") && !is_set("WAYLAND_DISPLAY") {
        return Err("there is no display to open a window on".into());
    }
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        if let Err(error) = reclaim_screen::init(cx) {
            fail(&error);
        }
        if options.is_still {
            set_reduce_motion_preference(ReduceMotionPreference::Reduce, cx);
        }
        let bounds = Bounds::centered(None, size(px(900.), px(680.)), cx);
        let window = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(SMALLEST),
            ..WindowOptions::default()
        };
        let answers = options.answers;
        if answers {
            cx.set_global(NamedBubbles);
        }
        // GPUI's own function, because the one of gpui-kit can start a driver that writes files.
        let window = cx.open_window(window, move |window, cx| {
            window.set_window_title("reclaim sample");
            let around = cx.new(|cx| Around::new(&options, window, cx));
            cx.new(|cx| Root::new(around, window, cx))
        });
        cx.spawn(async move |cx| match window.await {
            Ok(window) if answers => answer(window.into(), cx).await,
            Ok(_) => {}
            Err(error) => fail(&error),
        })
        .detach();
        cx.on_window_closed(|cx, _| cx.quit()).detach();
    });
    Ok(())
}

fn fail(error: &dyn Display) -> ! {
    eprintln!("the window couldn't open: {error:#}");
    std::process::exit(1)
}

/// Answers each line on the standard input with what is on the screen, in one line.
async fn answer(window: AnyWindowHandle, cx: &mut AsyncApp) {
    let has_line = || std::io::stdin().read_line(&mut String::new()).is_ok_and(|length| length > 0);
    while cx.background_executor().spawn(async move { has_line() }).await {
        let Ok(all) = cx.update_window(window, |_, window, _| window.elements()) else { return };
        let all = all.iter().map(|element| {
            let bounds = element.bounds();
            serde_json::json!({
                "role": element.role().map(|role| format!("{role:?}").to_lowercase()),
                "label": element.label(),
                "checked": element.checked(),
                "visible": element.visible(),
                "id": element.path().last().map(ToString::to_string),
                "x": f32::from(bounds.left()),
                "y": f32::from(bounds.top()),
                "width": f32::from(bounds.size.width),
                "height": f32::from(bounds.size.height),
            })
        });
        println!("{}", serde_json::Value::from_iter(all));
    }
}

/// Stands in for the app around the screen.
struct Around {
    sample: Rc<Sample>,
    screen: Entity<Screen>,
    /// Newer data, until it was shown.
    newer: Option<Sample>,
    is_running: bool,
    frames: usize,
    _events: Subscription,
}

impl Around {
    fn new(options: &Options, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sample = Rc::new((options.disk)(false));
        let screen = cx.new(|cx| {
            let news = News { about: "Nothing here is real".into(), ..News::default() };
            let mut screen = Screen::new(sample.disk.clone(), sample.clone(), news, options.view, window, cx);
            screen.set_appearance(options.appearance, cx);
            screen
        });
        let events = cx.subscribe_in(&screen, window, |app, _, event, window, cx| app.on_event(event, window, cx));
        Self { sample, screen, newer: Some((options.disk)(true)), is_running: false, frames: 0, _events: events }
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sample = self.sample.clone();
        self.screen.update(cx, |screen, cx| screen.show(sample.disk.clone(), sample, window, cx));
    }

    fn show_run(&mut self, run: &Run, window: &mut Window, cx: &mut Context<Self>) {
        self.screen.update(cx, |screen, cx| screen.show_run(run.clone(), window, cx));
    }

    fn on_event(&mut self, event: &Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::ViewChanged(view) => println!("view: {view:?}"),
            Event::Reveal(path) => println!("reveal: {}", path.display()),
            Event::Scan => self.show_newer(window, cx),
            // A made-up scan takes no time.
            Event::Stop => {}
            Event::Prepare(request) => {
                println!("prepare: {} ({} parts)", request.action.name, request.selection.parts.len());
                let request = request.clone();
                cx.spawn_in(window, async move |app, cx| {
                    cx.background_executor().timer(Duration::from_millis(150)).await;
                    app.update_in(cx, |app, window, cx| {
                        let plan = app.sample.plan(&request);
                        app.screen.update(cx, |screen, cx| screen.show_plan(request.id, plan, window, cx));
                    })
                })
                .detach();
            }
            Event::Run(confirmed) => {
                println!("run: {} (recovery file: {})", confirmed.request.action.name, confirmed.write_recovery);
                self.run(confirmed.clone(), window, cx);
            }
        }
    }

    /// Goes through the steps one after the other. Each changes the made-up disk, and nothing else.
    fn run(&mut self, confirmed: Confirmed, window: &mut Window, cx: &mut Context<Self>) {
        self.is_running = true;
        self.newer = None;
        let mut job = Job::new(&self.sample, &confirmed);
        cx.spawn_in(window, async move |app, cx| {
            let mut run = confirmed.start();
            let pause = Duration::from_millis((2_200 / run.steps.len() as u64).clamp(60, 420));
            while job.begin(&mut run) {
                app.update_in(cx, |app, window, cx| app.show_run(&run, window, cx))?;
                cx.background_executor().timer(pause).await;
                app.update_in(cx, |app, window, cx| {
                    job.carry_out(Rc::make_mut(&mut app.sample), &mut run);
                    app.show_run(&run, window, cx);
                })?;
            }
            app.update_in(cx, |app, window, cx| {
                job.finish(&app.sample, &mut run);
                app.show(window, cx);
                app.show_run(&run, window, cx);
                app.is_running = false;
                println!("done");
            })
        })
        .detach();
    }

    fn show_newer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_running {
            println!("newer data");
            self.sample = self.newer.take().map_or_else(|| self.sample.clone(), Rc::new);
            self.show(window, cx);
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "f5" => self.show_newer(window, cx),
            "f8" => println!("frames: {}", self.frames),
            _ => {}
        }
    }
}

impl Render for Around {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frames += 1;
        div().size_full().on_key_down(cx.listener(Self::on_key)).child(self.screen.clone())
    }
}
