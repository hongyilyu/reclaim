//! The window's content: a ring of bubbles, a list, and the last look before anything is removed.
//!
//! [`data`] has everything that goes in and comes out. [`Screen`] shows a disk, and [`Start`] is there until the app
//! has one.

mod around;
pub mod data;
mod label;
mod lines;
mod news;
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

pub use news::Start;
pub use screen::{SMALLEST, Screen};
pub use stage::NamedBubbles;
pub use text::{capitalized, few, size};
pub use theme::Appearance;

/// The system can't use the fonts that come with the app.
#[derive(Debug, thiserror::Error)]
#[error("the fonts of the app can't be used")]
pub struct FontError(#[source] Box<dyn std::error::Error + Send + Sync>);

/// Adds what the screen needs to the app. Call it once, before the first window opens.
///
/// # Errors
///
/// Fails if the fonts can't be used.
pub fn init(cx: &gpui_kit::App) -> Result<(), FontError> {
    theme::add_fonts(cx).map_err(|error| FontError(error.into()))
}
