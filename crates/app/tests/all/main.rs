//! The app on made-up folders. Each test has a home folder and a data folder of its own.
#![expect(clippy::unwrap_used, reason = "a failed step must stop the test")]

mod app;
mod checked;
mod fixture;
mod list;
mod store;
mod window;
