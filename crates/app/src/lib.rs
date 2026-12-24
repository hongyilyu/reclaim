//! The window of reclaim. It opens with the last scan at once and makes a new one in the background.
//!
//! What the window shows is a [`View`]. [`list::List`] is the plain one, and [`run`] takes any other.

mod app;
mod checked;
pub mod list;
pub mod store;
mod view;

use std::{
    env,
    path::{Path, PathBuf, absolute},
};

use anyhow::Context as _;
use clap::Parser;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Application, AsyncApp, Bounds, GraphicalEnvironment, Pixels, Size, WindowBounds,
    WindowOptions, WindowingRequest, base::Root, px, size,
};
#[cfg(target_os = "linux")]
use gpui_kit::{WindowingModes, platform};

pub use app::{App, Setup};
pub use checked::{Broken, Checked};
pub use view::{Event, Last, Now, Shown, View};

/// The name of the app and of its window.
pub const NAME: &str = "reclaim";
/// The smallest window that everything fits into.
const SMALLEST: Size<Pixels> = Size { width: px(560.), height: px(600.) };

/// What the user can say when they start the app.
#[derive(Debug, Parser)]
#[command(name = "reclaim-app", version, about = "Shows what takes the space on your disk, in a window")]
pub struct Arguments {
    /// The folder to scan, instead of the whole disk that holds your home folder
    folder: Option<PathBuf>,
    /// Your home folder, instead of the one the system says
    #[arg(long)]
    home: Option<PathBuf>,
    /// The folder where the app keeps its own data, instead of the usual place in your home folder
    #[arg(long)]
    data: Option<PathBuf>,
}

impl Arguments {
    /// Works out every folder, with the kinds that the app knows.
    ///
    /// # Errors
    ///
    /// Fails if there is no home folder, or if a path is empty.
    pub fn setup(self) -> anyhow::Result<Setup> {
        let usual = || env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|folder| folder.is_absolute());
        let usual = usual().filter(|_| cfg!(target_os = "linux") && self.home.is_none());
        let home = self.home.or_else(env::home_dir).context("your home folder could not be found")?;
        let home = absolute(home).context("the home folder can't be used")?;
        let data = self.data.unwrap_or_else(|| usual.unwrap_or_else(|| data_folder(&home)).join(NAME));
        let folder = self.folder.map(absolute).transpose().context("the folder to scan can't be used")?;
        let data = absolute(data).context("the folder for the app's data can't be used")?;
        Ok(Setup { kinds: reclaim_kinds::ALL, folder, home, data })
    }
}

/// Where the applications of a user keep their data.
fn data_folder(home: &Path) -> PathBuf {
    home.join(if cfg!(target_os = "macos") { "Library/Application Support" } else { ".local/share" })
}

/// Opens the window with this view, and stays until it is closed. `opened` gets the window once it is there.
///
/// Without a display, or if the window can't open for another reason, this says so and ends the program.
pub fn run<V: View>(setup: Setup, opened: impl FnOnce(AnyWindowHandle, &mut AsyncApp) + 'static) {
    let display = display();
    application().run(move |cx| {
        gpui_kit::init(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.spawn(async move |cx| match open::<V>(setup, display, cx).await {
            Ok(window) => opened(window, cx),
            Err(error) => {
                eprintln!("{NAME} can't open its window: {error:#}");
                std::process::exit(1);
            }
        })
        .detach();
    });
}

async fn open<V: View>(
    setup: Setup,
    display: GraphicalEnvironment,
    cx: &mut AsyncApp,
) -> anyhow::Result<AnyWindowHandle> {
    if cfg!(target_os = "linux") {
        let connected = cx.update(|cx| cx.request_windowing(WindowingRequest::Windowed(display)));
        connected.await.context("there is no display that works")?;
    }
    let window = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(900.), px(680.)), cx))),
            window_min_size: Some(SMALLEST),
            app_id: Some(NAME.to_owned()),
            ..WindowOptions::default()
        };
        cx.open_window(options, |window, cx| {
            window.set_window_title(NAME);
            let app = cx.new(|cx| App::<V>::new(setup, window, cx));
            cx.new(|cx| Root::new(app, window, cx))
        })
    });
    Ok(window.await?.into())
}

/// Starts without a display on Linux, because GPUI would do that by itself if there is none, and show nothing. When it
/// is asked to connect later, it says why it can't.
fn application() -> Application {
    #[cfg(target_os = "linux")]
    return platform::linux(WindowingModes::all()).with_windowing(WindowingRequest::Headless);
    #[cfg(not(target_os = "linux"))]
    gpui_kit::application()
}

/// The display that the environment names.
fn display() -> GraphicalEnvironment {
    GraphicalEnvironment {
        // With this the desktop lets a new window have the keyboard. GPUI drops it when it starts without a display.
        #[cfg(target_os = "linux")]
        activation_token: env::var("XDG_ACTIVATION_TOKEN").ok(),
        ..GraphicalEnvironment::detect()
    }
}
