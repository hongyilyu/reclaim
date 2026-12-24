//! The window's content: a ring of bubbles, a list, and the last look before anything is removed.
//!
//! [`data`] has everything that goes in and comes out. [`Screen`] is the view.

mod around;
pub mod data;
mod label;
mod lines;
mod pack;
mod pages;
mod paint;
mod panel;
mod ring;
mod rows;
mod screen;
mod shown;
mod stage;
mod state;
mod text;
mod theme;
mod widgets;

pub use screen::Screen;
pub use theme::Appearance;

/// Adds what the screen needs to the app. Call it once, before the first window opens.
///
/// # Errors
///
/// Fails if the fonts can't be used.
pub fn init(cx: &gpui_kit::App) -> gpui_kit::Result<()> {
    theme::add_fonts(cx)
}
