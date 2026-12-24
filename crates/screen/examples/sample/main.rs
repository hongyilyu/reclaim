//! Opens the screen on a made-up disk. Removing something only changes that disk in memory.
//!
//! `cargo run --example sample -- --help` tells more.

mod disks;
mod pretend;

use std::{error::Error, rc::Rc, time::Duration};

use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    Render, Styled as _, Subscription, Window, WindowAppearance, WindowBounds, WindowOptions, div, px, size,
};
use reclaim_screen::{
    Appearance, SMALLEST, Screen,
    data::{Confirmed, Event, Progress, Run, View},
};

use crate::{
    disks::{DISKS, Sample},
    pretend::Job,
};

const HELP: &str = "\
Opens the screen on a made-up disk. Nothing here can remove a real file.

cargo run --example sample -- [DISK] [--list] [--light | --dark] [--still] [--size WIDTHxHEIGHT]

  DISK             which disk to show at first
  --list           start with the list instead of the bubbles
  --light, --dark  don't follow the colors of the system
  --still          reduce motion
  --size           how big the window is

F5 brings newer data. F6 opens the next disk, unless something is being removed. F7 switches between light and dark.
F8 prints how many frames were drawn. Everything the screen asks for is printed too.
";

struct Options {
    /// Its place in [`DISKS`].
    disk: usize,
    view: View,
    appearance: Appearance,
    is_still: bool,
    size: (f32, f32),
}

impl Options {
    /// `None` if the user only wants to know how to use it.
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Option<Self>, String> {
        let mut options =
            Self { disk: 0, view: View::Bubbles, appearance: Appearance::System, is_still: false, size: (900., 680.) };
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--help" | "-h" => return Ok(None),
                "--list" => options.view = View::List,
                "--light" => options.appearance = Appearance::Light,
                "--dark" => options.appearance = Appearance::Dark,
                "--still" => options.is_still = true,
                "--size" => {
                    let size = args.next().unwrap_or_default();
                    let size = size.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                    options.size = size.ok_or("--size needs a value such as 900x680")?;
                    let (width, height) = (f32::from(SMALLEST.width), f32::from(SMALLEST.height));
                    if options.size.0 < width || options.size.1 < height {
                        return Err(format!("the smallest size is {width}x{height}"));
                    }
                }
                name => {
                    let disk = DISKS.iter().position(|(disk, _)| *disk == name);
                    options.disk =
                        disk.ok_or_else(|| format!("unknown argument {name}. The disks are {}", disk_names()))?;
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
    // Told to use a socket, the driver of gpui-kit removes the file that was there. Nothing here may remove a file.
    #[cfg(feature = "walk")]
    if std::env::var_os("GPUI_KIT_DRIVER").is_some_and(|driver| driver != "stdin") {
        return Err("GPUI_KIT_DRIVER can only be stdin here".into());
    }
    // Without a display GPUI reports success and shows nothing.
    if cfg!(target_os = "linux") && ["DISPLAY", "WAYLAND_DISPLAY"].iter().all(|name| std::env::var_os(name).is_none()) {
        return Err("there is no display to open a window on".into());
    }
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        if let Err(error) = reclaim_screen::init(cx) {
            eprintln!("{error}");
        }
        if options.is_still {
            gpui_kit::base::set_reduce_motion_preference(gpui_kit::base::ReduceMotionPreference::Reduce, cx);
        }
        let bounds = Bounds::centered(None, size(px(options.size.0), px(options.size.1)), cx);
        let window = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(SMALLEST),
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
    view: View,
    appearance: Appearance,
    is_running: bool,
    frames: usize,
    _events: Subscription,
}

impl Around {
    fn new(options: &Options, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let disk = options.disk;
        let sample = Rc::new(DISKS[disk].1());
        let (screen, events) = Self::open(&sample, options.view, options.appearance, window, cx);
        let (view, appearance) = (options.view, options.appearance);
        Self { sample, disk, screen, view, appearance, is_running: false, frames: 0, _events: events }
    }

    /// Every disk has a screen of its own, so nothing that was open or picked on one can count for another.
    fn open(
        sample: &Rc<Sample>,
        view: View,
        appearance: Appearance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<Screen>, Subscription) {
        let screen = cx.new(|cx| {
            let mut screen = Screen::new(sample.disk.clone(), sample.clone(), view, window, cx);
            screen.set_appearance(appearance, cx);
            screen
        });
        let events = cx.subscribe_in(&screen, window, |app, _, event, window, cx| app.on_event(event, window, cx));
        (screen, events)
    }

    fn show(&mut self, sample: Sample, window: &mut Window, cx: &mut Context<Self>) {
        self.sample = Rc::new(sample);
        let sample = self.sample.clone();
        self.screen.update(cx, |screen, cx| screen.show(sample.disk.clone(), sample, window, cx));
    }

    fn on_event(&mut self, event: &Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::ViewChanged(view) => {
                println!("view: {view:?}");
                self.view = *view;
            }
            Event::Reveal(path) => println!("reveal: {}", path.display()),
            Event::Prepare(request) => {
                println!("prepare: {} ({} parts)", request.action.name, request.selection.parts.len());
                let (request, screen) = (request.clone(), self.screen.downgrade());
                cx.spawn_in(window, async move |app, cx| {
                    cx.background_executor().timer(Duration::from_millis(150)).await;
                    app.update_in(cx, |app, window, cx| {
                        let plan = app.sample.plan(&request);
                        let _ = screen.update(cx, |screen, cx| screen.show_plan(request.id, plan, window, cx));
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
        let mut job = Job::new(&self.sample, &confirmed);
        cx.spawn_in(window, async move |app, cx| {
            let mut run = confirmed.start();
            let count = run.steps.len() + usize::from(run.recovery.is_some());
            let pause = Duration::from_millis((2_200 / count.max(1) as u64).clamp(60, 420));
            if run.recovery.is_some() {
                run.recovery = Some(Progress::Now);
                app.update_in(cx, |app, window, cx| app.show_run(&run, window, cx))?;
                cx.background_executor().timer(pause).await;
                run.recovery = Some(Progress::Done);
            }
            for step in 0..run.steps.len() {
                run.steps[step].1 = Progress::Now;
                app.update_in(cx, |app, window, cx| app.show_run(&run, window, cx))?;
                cx.background_executor().timer(pause).await;
                run.steps[step].1 = app.update(cx, |app, _| job.carry_out(Rc::make_mut(&mut app.sample), step))?;
                if matches!(run.steps[step].1, Progress::Failed(_)) {
                    run.steps[step + 1..].iter_mut().for_each(|(_, progress)| *progress = Progress::NotReached);
                    break;
                }
            }
            app.update_in(cx, |app, window, cx| {
                run.result = Some(job.result(&app.sample, &run));
                app.show((*app.sample).clone(), window, cx);
                app.show_run(&run, window, cx);
                app.is_running = false;
                println!("done");
            })
        })
        .detach();
    }

    fn show_run(&mut self, run: &Run, window: &mut Window, cx: &mut Context<Self>) {
        self.screen.update(cx, |screen, cx| screen.show_run(run.clone(), window, cx));
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "f5" => {
                println!("newer data");
                self.show(self.sample.later(), window, cx);
            }
            // A removal belongs to the disk it was confirmed for.
            "f6" if !self.is_running => {
                self.disk = (self.disk + 1) % DISKS.len();
                let (name, sample) = DISKS[self.disk];
                println!("disk: {name}");
                self.sample = Rc::new(sample());
                (self.screen, self._events) = Self::open(&self.sample, self.view, self.appearance, window, cx);
                cx.notify();
            }
            "f7" => {
                let is_dark = match self.appearance {
                    Appearance::System => {
                        matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark)
                    }
                    appearance => appearance == Appearance::Dark,
                };
                self.appearance = if is_dark { Appearance::Light } else { Appearance::Dark };
                let appearance = self.appearance;
                self.screen.update(cx, |screen, cx| screen.set_appearance(appearance, cx));
            }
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
