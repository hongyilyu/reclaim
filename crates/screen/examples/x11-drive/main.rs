//! Sends real X11 input to a window on the current DISPLAY, and takes pictures of what the X server shows.
//!
//! `x11-drive TITLE FOLDER` waits for the window and then reads one command per line. It answers `ok` to each, and ends
//! at the first one that fails. It only works on the private display of `walk/display.sh`, and only writes new files
//! into FOLDER.
//!
//! ```text
//! move X Y | click X Y [TIMES] | press X Y | release X Y | wheel X Y NOTCHES | key NAME [TIMES] | resize W H
//! shot NAME | still NAME
//! ```
//!
//! Positions are pixels inside the window. Positive notches scroll down. `shift-tab` holds Shift. `shot` saves a picture
//! as FOLDER/NAME.png, and `still` waits until two pictures in a row are the same.

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("this only works with an X server");
}

#[cfg(target_os = "linux")]
fn main() -> linux::Result<()> {
    linux::main()
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{error::Error, io::BufRead as _, path::PathBuf, thread::sleep, time::Duration};

    use x11rb::{
        connection::Connection as _,
        protocol::{
            xproto::{
                AtomEnum, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConfigureWindowAux, ConnectionExt as _,
                ImageFormat, InputFocus, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT, Window,
            },
            xtest::ConnectionExt as _,
        },
        rust_connection::RustConnection,
    };

    pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

    pub fn main() -> Result<()> {
        let (Some(title), Some(folder)) = (std::env::args().nth(1), std::env::args_os().nth(2)) else {
            return Err("x11-drive needs the title of the window and a folder for pictures".into());
        };
        let private = std::env::var_os("WALK_DISPLAY");
        if private.is_none() || private != std::env::var_os("DISPLAY") {
            return Err("run this inside walk/display.sh, so that it can't click on a real desktop".into());
        }
        let (connection, screen) = x11rb::connect(None)?;
        let root = connection.setup().roots[screen].root;
        let window = wait_for_window(&connection, root, &title)?;
        let driver = Driver { connection, root, window, folder: folder.into() };
        println!("ok");
        for line in std::io::stdin().lock().lines() {
            let line = line?;
            driver.run(&line).map_err(|error| format!("{line:?} didn't work: {error}"))?;
            println!("ok");
        }
        Ok(())
    }

    struct Driver {
        connection: RustConnection,
        root: Window,
        window: Window,
        folder: PathBuf,
    }

    impl Driver {
        fn run(&self, line: &str) -> Result<()> {
            let words: Vec<&str> = line.split_whitespace().collect();
            match *words.as_slice() {
                ["move", x, y] => self.move_to(x.parse()?, y.parse()?),
                ["click", x, y] => self.click(x.parse()?, y.parse()?, 1),
                ["click", x, y, times] => self.click(x.parse()?, y.parse()?, times.parse()?),
                ["press", x, y] => {
                    self.move_to(x.parse()?, y.parse()?)?;
                    self.fake(BUTTON_PRESS_EVENT, 1, 0, 0)
                }
                ["release", x, y] => {
                    self.move_to(x.parse()?, y.parse()?)?;
                    self.fake(BUTTON_RELEASE_EVENT, 1, 0, 0)
                }
                ["wheel", x, y, notches] => {
                    self.move_to(x.parse()?, y.parse()?)?;
                    let notches: i32 = notches.parse()?;
                    (0..notches.abs()).try_for_each(|_| self.button(if notches > 0 { 5 } else { 4 }))
                }
                ["key", name] => self.key(name, 1),
                ["key", name, times] => self.key(name, times.parse()?),
                ["resize", width, height] => {
                    let size = ConfigureWindowAux::new().width(width.parse::<u32>()?).height(height.parse::<u32>()?);
                    Ok(self.connection.configure_window(self.window, &size)?.check()?)
                }
                ["shot", name] => self.save(&self.picture()?, name),
                ["still", name] => self.save(&self.still()?, name),
                _ => Err(format!("unknown command {line:?}").into()),
            }
        }

        fn click(&self, x: i16, y: i16, times: usize) -> Result<()> {
            self.move_to(x, y)?;
            (0..times).try_for_each(|_| self.button(1))
        }

        /// There is no window manager, so the window gets the keyboard first.
        fn key(&self, name: &str, times: usize) -> Result<()> {
            self.connection.set_input_focus(InputFocus::PARENT, self.window, x11rb::CURRENT_TIME)?.check()?;
            let (shift, name) = name.strip_prefix("shift-").map_or((None, name), |name| (Some("shift"), name));
            let shift = shift.map(|shift| self.keycode(shift)).transpose()?;
            let key = self.keycode(name)?;
            for _ in 0..times {
                shift.map(|shift| self.fake(KEY_PRESS_EVENT, shift, 0, 0)).transpose()?;
                self.fake(KEY_PRESS_EVENT, key, 0, 0)?;
                self.fake(KEY_RELEASE_EVENT, key, 0, 0)?;
                shift.map(|shift| self.fake(KEY_RELEASE_EVENT, shift, 0, 0)).transpose()?;
            }
            Ok(())
        }

        fn keycode(&self, name: &str) -> Result<u8> {
            let symbol = match name {
                "escape" => 0xff1b,
                "tab" => 0xff09,
                "enter" => 0xff0d,
                "space" => 0x20,
                "shift" => 0xffe1,
                "home" => 0xff50,
                "right" => 0xff53,
                "down" => 0xff54,
                "pagedown" => 0xff56,
                "end" => 0xff57,
                "f5" => 0xffc2,
                "f8" => 0xffc5,
                _ => return Err(format!("unknown key {name}").into()),
            };
            let (first, last) = (self.connection.setup().min_keycode, self.connection.setup().max_keycode);
            let keys = self.connection.get_keyboard_mapping(first, last - first + 1)?.reply()?;
            let per_key = usize::from(keys.keysyms_per_keycode);
            let at = keys.keysyms.chunks(per_key).position(|symbols| symbols.contains(&symbol));
            let at = at.ok_or_else(|| format!("the keyboard has no {name}"))?;
            Ok(first + u8::try_from(at)?)
        }

        fn move_to(&self, x: i16, y: i16) -> Result<()> {
            let at = self.connection.translate_coordinates(self.window, self.root, x, y)?.reply()?;
            self.fake(MOTION_NOTIFY_EVENT, 0, at.dst_x, at.dst_y)
        }

        fn button(&self, button: u8) -> Result<()> {
            self.fake(BUTTON_PRESS_EVENT, button, 0, 0)?;
            self.fake(BUTTON_RELEASE_EVENT, button, 0, 0)
        }

        fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) -> Result<()> {
            self.connection.xtest_fake_input(kind, detail, x11rb::CURRENT_TIME, self.root, x, y, 0)?.check()?;
            sleep(Duration::from_millis(12));
            Ok(())
        }

        /// What the window shows once it doesn't change anymore.
        fn still(&self) -> Result<Picture> {
            let mut before = self.picture()?;
            for _ in 0..80 {
                sleep(Duration::from_millis(120));
                let picture = self.picture()?;
                if picture == before {
                    return Ok(picture);
                }
                before = picture;
            }
            Err("the window never looks the same".into())
        }

        /// Writes a picture into a file that doesn't exist yet.
        fn save(&self, picture: &Picture, name: &str) -> Result<()> {
            if name.contains('/') {
                return Err("a picture has a name and no path".into());
            }
            let file = std::fs::File::create_new(self.folder.join(name).with_extension("png"))?;
            let mut encoder =
                png::Encoder::new(std::io::BufWriter::new(file), picture.width.into(), picture.height.into());
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header()?;
            writer.write_image_data(&picture.rgb)?;
            Ok(writer.finish()?)
        }

        fn picture(&self) -> Result<Picture> {
            let area = self.connection.get_geometry(self.window)?.reply()?;
            let (width, height) = (area.width, area.height);
            let image =
                self.connection.get_image(ImageFormat::Z_PIXMAP, self.window, 0, 0, width, height, !0)?.reply()?;
            let rgb = image.data.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
            Ok(Picture { width, height, rgb })
        }
    }

    #[derive(PartialEq)]
    struct Picture {
        width: u16,
        height: u16,
        rgb: Vec<u8>,
    }

    fn wait_for_window(connection: &RustConnection, root: Window, title: &str) -> Result<Window> {
        for _ in 0..200 {
            if let Some(window) = find(connection, root, title)? {
                return Ok(window);
            }
            sleep(Duration::from_millis(50));
        }
        Err(format!("no window titled {title:?} after 10 seconds").into())
    }

    fn find(connection: &RustConnection, parent: Window, title: &str) -> Result<Option<Window>> {
        for child in connection.query_tree(parent)?.reply()?.children {
            let name = connection.get_property(false, child, AtomEnum::WM_NAME, AtomEnum::ANY, 0, 256)?.reply();
            if name.is_ok_and(|name| name.value == title.as_bytes()) {
                return Ok(Some(child));
            }
            if let Some(found) = find(connection, child, title)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }
}
