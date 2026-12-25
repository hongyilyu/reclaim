//! The window of reclaim. It opens with the last scan at once and makes a new one in the background.
//!
//! What the window shows is a [`View`], and [`Chosen`] is the one in use.

mod app;
mod checked;
mod list;
pub mod store;
mod view;

use std::{
    env,
    ffi::OsString,
    io,
    path::{Path, PathBuf, absolute},
};

use anyhow::Context as _;
use clap::Parser;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Application, AsyncApp, Bounds, GraphicalEnvironment, Pixels, Size, Task,
    WindowBounds, WindowHandle, WindowOptions, WindowingRequest, base::Root, px, size,
};
#[cfg(target_os = "linux")]
use gpui_kit::{WindowingModes, platform};
use reclaim_core::Kind;

pub use app::App;
pub use checked::{Broken, Checked};
pub use list::List;
pub use view::{Event, Now, Shown, View};

/// The view that the window has. This is the line that chooses it.
pub type Chosen = List;

/// The name of the app and of its window.
pub const NAME: &str = "reclaim";
/// The smallest window that everything fits into.
const SMALLEST: Size<Pixels> = Size { width: px(560.), height: px(600.) };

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
        // With another home folder, nothing goes into the data of the user who runs this.
        let usual = env::var_os("XDG_DATA_HOME").filter(|_| self.home.is_none());
        let home = self.home.or_else(env::home_dir).context("your home folder could not be found")?;
        let home = whole(&home).context("the home folder can't be used")?;
        let data = self.data.unwrap_or_else(|| data_folder(&home, usual));
        let folder = self.folder.as_deref().map(whole).transpose().context("the folder to scan can't be used")?;
        let data = whole(&data).context("the folder for the app's data can't be used")?;
        Ok(Setup { kinds: reclaim_kinds::ALL, folder, home, data })
    }
}

/// The path from the start, and the same whether it was written with a slash at its end or not. Links and `..` stay,
/// because the folder can be gone while its last scan is still there to show.
fn whole(path: &Path) -> io::Result<PathBuf> {
    Ok(absolute(path)?.components().collect())
}

/// Where the app keeps its own data, unless the user says otherwise. `usual` is what the desktop says on Linux.
fn data_folder(home: &Path, usual: Option<OsString>) -> PathBuf {
    let usual = usual.map(PathBuf::from).filter(|folder| cfg!(target_os = "linux") && folder.is_absolute());
    let in_home = if cfg!(target_os = "macos") { "Library/Application Support" } else { ".local/share" };
    usual.unwrap_or_else(|| home.join(in_home)).join(NAME)
}

/// Opens the window, and stays until it is closed. `opened` gets the window once it is there.
///
/// Without a display, or if the window can't open for another reason, this says so and ends the program.
pub fn run(setup: Setup, opened: impl FnOnce(AnyWindowHandle, &mut AsyncApp) + 'static) {
    let display = display();
    application().run(move |cx| {
        gpui_kit::init(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.spawn(async move |cx| {
            let window = async {
                connect(display, cx).await?;
                cx.update(|cx| open::<Chosen>(setup, cx))?.await
            };
            match window.await {
                Ok(window) => opened(window.into(), cx),
                Err(error) => {
                    eprintln!("{NAME} can't open its window: {error:#}");
                    std::process::exit(1);
                }
            }
        })
        .detach();
    });
}

async fn connect(display: GraphicalEnvironment, cx: &mut AsyncApp) -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    if display.guess_compositor() == "headless" {
        anyhow::bail!("there is no display. Neither DISPLAY nor WAYLAND_DISPLAY says where one is");
    }
    if cfg!(target_os = "linux") {
        let connected = cx.update(|cx| cx.request_windowing(WindowingRequest::Windowed(display)));
        connected.await.context("the display doesn't work")?;
    }
    Ok(())
}

/// Opens the window with this view, once there is a display.
///
/// # Errors
///
/// Fails if the view can't be prepared. The task fails if the window can't open.
pub fn open<V: View>(setup: Setup, cx: &mut gpui_kit::App) -> anyhow::Result<Task<anyhow::Result<WindowHandle<Root>>>> {
    V::init(cx)?;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(900.), px(680.)), cx))),
        window_min_size: Some(SMALLEST),
        app_id: Some(NAME.to_owned()),
        ..WindowOptions::default()
    };
    Ok(cx.open_window(options, |window, cx| {
        window.set_window_title(NAME);
        let app = cx.new(|cx| App::<V>::new(setup, window, cx));
        cx.new(|cx| Root::new(app, window, cx))
    }))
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

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a failed step must stop the test")]
mod tests {
    use super::*;

    fn setup(arguments: &[&str]) -> Setup {
        Arguments::try_parse_from([&["reclaim-app"], arguments].concat()).unwrap().setup().unwrap()
    }

    /// Whoever tries something with a made-up home folder and forgets the rest doesn't touch their own data.
    #[test]
    fn with_another_home_folder_the_data_goes_in_there() {
        let setup = setup(&["--home", "/made/up"]);
        assert_eq!((setup.home.to_str(), setup.folder), (Some("/made/up"), None));
        assert!(setup.data.starts_with("/made/up") && setup.data.ends_with(NAME), "{:?}", setup.data);
    }

    #[test]
    fn a_folder_is_the_same_with_a_slash_at_its_end() {
        let folder = |name: &str| setup(&[name, "--home", "/a", "--data", "/b/"]).folder.unwrap().into_os_string();
        assert_eq!([folder("/a/b"), folder("/a/b/"), folder("/a//b/.")], ["/a/b"; 3]);
        assert_eq!(folder("b"), env::current_dir().unwrap().join("b"));
        assert_eq!(setup(&["--data", "/b/", "--home", "/a"]).data.into_os_string(), "/b");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_desktop_says_where_data_goes() {
        let folder = |usual: Option<&str>| data_folder(Path::new("/a"), usual.map(OsString::from));
        assert_eq!(folder(Some("/data")), Path::new("/data/reclaim"));
        assert_eq!(
            [folder(None), folder(Some("")), folder(Some("data"))],
            ["/a/.local/share/reclaim"; 3].map(PathBuf::from)
        );
    }
}
