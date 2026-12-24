//! The desktop app.

use clap::Parser as _;
use reclaim_app::{Arguments, run};

fn main() -> anyhow::Result<()> {
    run(Arguments::parse().setup()?, |_, _| ());
    Ok(())
}
