//! `reclaim scan` prints what takes the space on a disk.

mod json;
mod table;

use std::{
    env,
    io::{self, IsTerminal, Write},
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use reclaim_core::{Holder, Options, Progress, Scan, scan};

#[derive(Parser)]
#[command(name = "reclaim", version, about = "Shows what takes the space on your disk")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List projects, package caches and everything else by size. This never changes anything
    Scan(ScanArguments),
}

#[derive(Args)]
struct ScanArguments {
    /// The folder to scan, instead of the whole disk that holds your home folder
    folder: Option<PathBuf>,
    /// List the parts of each unit too
    #[arg(long)]
    parts: bool,
    /// Print everything as JSON
    #[arg(long)]
    json: bool,
    /// Say what clearing this frees. Repeat it for several, because the answer for all of them
    /// together isn't the sum. Takes a unit's key, or a part's, as --json prints them
    #[arg(long, value_name = "KEY")]
    select: Vec<String>,
}

fn main() -> Result<()> {
    let Command::Scan(arguments) = Cli::parse().command;
    let home = env::home_dir().context("your home folder could not be found")?;
    let threads = thread::available_parallelism().map_or(8, usize::from).min(16);
    let options = Options { folder: arguments.folder, home, threads };

    let started = Instant::now();
    let scan = scan_with_progress(&options)?;
    eprintln!("Scanned {} in {:.1} s", reclaim_core::text(&scan.root), started.elapsed().as_secs_f64());

    let selection = arguments.select.iter().map(|key| find(&scan, key)).collect::<Result<Vec<_>>>()?.concat();
    let selection = (!arguments.select.is_empty()).then(|| scan.frees(&selection));
    let mut output = String::new();
    if arguments.json {
        output = serde_json::to_string_pretty(&json::of(&scan, selection))?;
        output.push('\n');
    } else {
        table::write(&mut output, &scan, arguments.parts, selection)?;
    }
    match io::stdout().write_all(output.as_bytes()) {
        // The reader has seen enough, as `head` does.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        written => Ok(written?),
    }
}

fn scan_with_progress(options: &Options) -> Result<Scan> {
    let progress = Arc::new(Progress::default());
    if !io::stderr().is_terminal() {
        return Ok(scan(reclaim_kinds::ALL, options, &progress)?);
    }
    thread::scope(|scope| {
        let scanning = scope.spawn(|| scan(reclaim_kinds::ALL, options, &progress));
        while !scanning.is_finished() {
            let (found, measured) = (progress.found(), progress.measured());
            if measured == 0 {
                eprint!("\r{found} files and folders found\x1b[K");
            } else {
                eprint!("\r{measured} of {found} files and folders measured\x1b[K");
            }
            thread::sleep(Duration::from_millis(100));
        }
        eprint!("\r\x1b[K");
        match scanning.join() {
            Ok(result) => Ok(result?),
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

/// The key of a part, unique in a whole scan.
fn key(unit: &str, part: &str) -> String {
    format!("{unit}#{part}")
}

fn find(scan: &Scan, wanted: &str) -> Result<Vec<Holder>> {
    let mut found = Vec::new();
    for unit in &scan.units {
        let parts = unit.holders().zip(&unit.unit.parts);
        let parts = parts.filter(|(_, part)| unit.unit.key == wanted || key(&unit.unit.key, &part.key) == wanted);
        found.extend(parts.map(|(holder, _)| holder));
    }
    if found.is_empty() {
        bail!("nothing in this scan has the key {wanted:?}. --json lists the keys");
    }
    Ok(found)
}
