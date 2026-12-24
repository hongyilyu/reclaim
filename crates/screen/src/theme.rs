//! Colors and fonts.

use std::borrow::Cow;

use gpui_kit::{App, Font, FontWeight, Hsla, Rgba, WindowAppearance, font, rgb};

use crate::data::Hue;

/// Which colors the screen uses.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Appearance {
    /// The same as the rest of the system.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

/// The colors of the parts of the screen that don't depend on a section.
pub(crate) struct Theme {
    /// Around the ring.
    pub ground: Rgba,
    /// Inside the ring.
    pub air: Rgba,
    /// Free space on the ring, and parts that stay.
    pub faint: Rgba,
    /// Behind lists and text.
    pub panel: Rgba,
    pub hover: Rgba,
    pub line: Rgba,
    /// Behind the view that is picked.
    pub toggle: Rgba,
    pub ink: Rgba,
    /// For text that matters less.
    pub ink2: Rgba,
    pub blue: Shades,
    pub pink: Shades,
    pub amber: Shades,
    pub gray: Shades,
    /// For what couldn't be read.
    pub unread: Shades,
}

/// The colors of one section.
#[derive(Clone, Copy)]
pub(crate) struct Shades {
    pub full: Rgba,
    /// For what grows back, and between the stripes of what is the user's call.
    pub soft: Rgba,
    /// For text on the full color.
    pub on: Rgba,
}

impl Theme {
    pub(crate) fn new(appearance: Appearance, system: WindowAppearance) -> Self {
        let dark = match appearance {
            Appearance::System => matches!(system, WindowAppearance::Dark | WindowAppearance::VibrantDark),
            Appearance::Light => false,
            Appearance::Dark => true,
        };
        let shades = |full, soft, on| Shades { full: rgb(full), soft: rgb(soft), on: rgb(on) };
        if dark {
            Self {
                ground: rgb(0x0e1a24),
                air: rgb(0x1d3342),
                faint: rgb(0x24394a),
                panel: rgb(0x162734),
                hover: rgb(0x1e3343),
                line: rgb(0x2c4254),
                toggle: rgb(0x2c4254),
                ink: rgb(0xe9f1f7),
                ink2: rgb(0x9fb4c4),
                blue: shades(0x4668e4, 0x22376f, 0xffffff),
                pink: shades(0xc64779, 0x54233c, 0xffffff),
                amber: shades(0xc99230, 0x4b3916, 0x171003),
                gray: shades(0x4d6375, 0x24394a, 0xffffff),
                unread: shades(0x637888, 0x162734, 0xe9f1f7),
            }
        } else {
            Self {
                ground: rgb(0xdfe8f0),
                air: rgb(0xffffff),
                faint: rgb(0xcbd8e3),
                panel: rgb(0xf7fafc),
                hover: rgb(0xe8eff5),
                line: rgb(0xc2d0dc),
                toggle: rgb(0xf7fafc),
                ink: rgb(0x14222e),
                ink2: rgb(0x4a6072),
                blue: shades(0x2f55d4, 0xc5d2f6, 0xffffff),
                pink: shades(0xcf3f74, 0xf3cbda, 0xffffff),
                amber: shades(0xdd9a1c, 0xf5dfb0, 0x1e1604),
                gray: shades(0x9db0bc, 0xd0dce5, 0x14222e),
                unread: shades(0x8a9caa, 0xeef3f7, 0x14222e),
            }
        }
    }

    pub(crate) fn shades(&self, hue: Option<Hue>) -> Shades {
        match hue {
            Some(Hue::Blue) => self.blue,
            Some(Hue::Pink) => self.pink,
            Some(Hue::Amber) => self.amber,
            Some(Hue::Gray) => self.gray,
            None => self.unread,
        }
    }
}

/// A mix of two colors.
pub(crate) fn mix(from: Rgba, to: Rgba, part: f32) -> Rgba {
    let mix = |from, to| crate::ring::lerp(from, to, part);
    Rgba { r: mix(from.r, to.r), g: mix(from.g, to.g), b: mix(from.b, to.b), a: mix(from.a, to.a) }
}

pub(crate) fn fade(color: Rgba, alpha: f32) -> Hsla {
    Hsla::from(Rgba { a: color.a * alpha, ..color })
}

pub(crate) const SANS: &str = "Sofia Sans";
const NARROW: &str = "Sofia Sans Semi Condensed";

/// The font of the labels in and around the ring.
pub(crate) fn narrow(weight: FontWeight) -> Font {
    Font { weight, ..font(NARROW) }
}

/// The font of everything else.
pub(crate) fn sans(weight: FontWeight) -> Font {
    Font { weight, ..font(SANS) }
}

/// Adds the fonts. Scripts they don't have come from the system.
pub(crate) fn add_fonts(cx: &App) -> gpui_kit::Result<()> {
    let fonts: [&'static [u8]; 5] = [
        include_bytes!("../fonts/SofiaSans-Regular.ttf"),
        include_bytes!("../fonts/SofiaSans-SemiBold.ttf"),
        include_bytes!("../fonts/SofiaSans-Bold.ttf"),
        include_bytes!("../fonts/SofiaSansSemiCondensed-Regular.ttf"),
        include_bytes!("../fonts/SofiaSansSemiCondensed-Bold.ttf"),
    ];
    cx.text_system().add_fonts(fonts.into_iter().map(Cow::Borrowed).collect())
}
