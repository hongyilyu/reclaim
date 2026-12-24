//! Opens the screen on a made-up disk. Removing something only changes that disk in memory.
//!
//! ```text
//! cargo run --example sample -- [DISK] [--list] [--light | --dark] [--still] [--size WIDTHxHEIGHT]
//! ```
//!
//! F5 brings newer data, F6 opens the next disk, F7 switches between light and dark, and F8 prints how many frames were
//! drawn. Everything the screen asks for is printed.

mod disks;
mod pretend;

use std::{error::Error, rc::Rc, time::Duration};

use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    Render, Styled as _, Subscription, Window, WindowBounds, WindowOptions, div, px, size,
};
use reclaim_screen::{
    Appearance, Screen,
    data::{Confirmed, Event, Progress, View},
};

use crate::disks::{NAMES, Sample};

struct Options {
    disk: String,
    view: View,
    appearance: Appearance,
    is_still: bool,
    size: (f32, f32),
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self {
            disk: NAMES[0].to_owned(),
            view: View::Bubbles,
            appearance: Appearance::System,
            is_still: false,
            size: (900., 680.),
        };
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--list" => options.view = View::List,
                "--light" => options.appearance = Appearance::Light,
                "--dark" => options.appearance = Appearance::Dark,
                "--still" => options.is_still = true,
                "--size" => {
                    let size = args.next().unwrap_or_default();
                    let size = size.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                    options.size = size.ok_or("--size needs a value such as 900x680")?;
                }
                name if NAMES.contains(&name) => options.disk = arg,
                _ => return Err(format!("unknown argument {arg}. The disks are {}", NAMES.join(", "))),
            }
        }
        Ok(options)
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let options = Options::parse(std::env::args().skip(1))?;
    // Without a display GPUI reports success and shows nothing.
    if cfg!(target_os = "linux") && ["DISPLAY", "WAYLAND_DISPLAY"].iter().all(|name| std::env::var_os(name).is_none()) {
        return Err("there is no display to open a window on".into());
    }
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        if let Err(error) = reclaim_screen::init(cx) {
            eprintln!("the fonts can't be used: {error:#}");
        }
        if options.is_still {
            gpui_kit::base::set_reduce_motion_preference(gpui_kit::base::ReduceMotionPreference::Reduce, cx);
        }
        let bounds = Bounds::centered(None, size(px(options.size.0), px(options.size.1)), cx);
        let window = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(560.), px(480.))),
            ..WindowOptions::default()
        };
        let window = gpui_kit::open_window(window, cx, move |window, cx| {
            window.set_window_title("reclaim sample");
            cx.new(|cx| Around::new(&options, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(error) = window.await {
                eprintln!("the window couldn't open: {error:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
    });
    Ok(())
}

/// Stands in for the app around the screen.
struct Around {
    sample: Rc<Sample>,
    disk: usize,
    screen: Entity<Screen>,
    is_dark: bool,
    frames: usize,
    _events: Subscription,
}

impl Around {
    fn new(options: &Options, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let disk = NAMES.iter().position(|name| *name == options.disk).unwrap_or_default();
        let sample = Rc::new(load(disk));
        let screen = cx.new(|cx| {
            let mut screen = Screen::new(sample.disk.clone(), sample.clone(), options.view, window, cx);
            screen.set_appearance(options.appearance, cx);
            screen
        });
        let events = cx.subscribe_in(&screen, window, |app, _, event, window, cx| app.on_event(event, window, cx));
        Self { sample, disk, screen, is_dark: options.appearance == Appearance::Dark, frames: 0, _events: events }
    }

    fn show(&mut self, sample: Sample, window: &mut Window, cx: &mut Context<Self>) {
        self.sample = Rc::new(sample);
        let sample = self.sample.clone();
        self.screen.update(cx, |screen, cx| screen.show(sample.disk.clone(), sample, window, cx));
    }

    fn on_event(&mut self, event: &Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::ViewChanged(view) => println!("view: {view:?}"),
            Event::Reveal(path) => println!("reveal: {}", path.display()),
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

    /// Goes through the steps one after the other, and changes nothing but the made-up disk.
    fn run(&mut self, confirmed: Confirmed, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |app, cx| {
            let mut run = confirmed.start();
            let extra = run.steps.len() - confirmed.plan.steps.len();
            let pause = Duration::from_millis((2_200 / run.steps.len().max(1) as u64).clamp(60, 420));
            let mut has_failed = false;
            for at in 0..run.steps.len() {
                if has_failed {
                    run.steps[at].1 = Progress::NotReached;
                    continue;
                }
                run.steps[at].1 = Progress::Now;
                app.update_in(cx, |app, window, cx| {
                    app.screen.update(cx, |screen, cx| screen.show_run(run.clone(), window, cx));
                })?;
                cx.background_executor().timer(pause).await;
                run.steps[at].1 = match at.checked_sub(extra) {
                    None => Progress::Done,
                    Some(step) => app.update(cx, |app, _| app.sample.carry_out(&confirmed.request, step))?,
                };
                has_failed = matches!(run.steps[at].1, Progress::Failed(_));
            }
            app.update_in(cx, |app, window, cx| {
                let recovery = confirmed.plan.recovery.as_ref().filter(|_| extra > 0).map(|file| file.path.clone());
                let after = app.sample.after(&confirmed.request, &mut run, recovery);
                app.show(after, window, cx);
                app.screen.update(cx, |screen, cx| screen.show_run(run, window, cx));
                println!("done");
            })
        })
        .detach();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "f5" => {
                println!("newer data");
                self.show(self.sample.later(), window, cx);
            }
            "f6" => {
                self.disk = (self.disk + 1) % NAMES.len();
                println!("disk: {}", NAMES[self.disk]);
                self.show(load(self.disk), window, cx);
            }
            "f7" => {
                self.is_dark = !self.is_dark;
                let appearance = if self.is_dark { Appearance::Dark } else { Appearance::Light };
                self.screen.update(cx, |screen, cx| screen.set_appearance(appearance, cx));
            }
            "f8" => println!("frames: {}", self.frames),
            _ => {}
        }
    }
}

fn load(disk: usize) -> Sample {
    // Every name has a disk, and a test makes sure of it.
    disks::sample(NAMES[disk]).unwrap_or_else(|| unreachable!("{} has no disk", NAMES[disk]))
}

impl Render for Around {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frames += 1;
        div().size_full().on_key_down(cx.listener(Self::on_key)).child(self.screen.clone())
    }
}
