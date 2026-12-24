//! The desktop app.

use clap::Parser as _;
use reclaim_app::{Arguments, list::List, run};

fn main() -> anyhow::Result<()> {
    let setup = Arguments::parse().setup()?;
    // This is the line that chooses the view.
    run::<List>(setup, |_, _| ());
    Ok(())
}
