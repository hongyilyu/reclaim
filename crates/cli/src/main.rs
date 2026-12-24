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
    /// List projects, applications, package caches, large folders and everything else by size. This
    /// never changes anything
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
    /// together isn't the sum. Takes the key of a unit, a part or a large folder, as --json prints it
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

    let selected: Vec<_> = arguments.select.iter().map(|wanted| (wanted, find(&scan, wanted))).collect();
    let unknown: Vec<_> =
        selected.iter().filter(|(_, holders)| holders.is_empty()).map(|(wanted, _)| *wanted).collect();
    let selection = (!selected.is_empty() && unknown.is_empty())
        .then(|| scan.frees(&selected.iter().flat_map(|(_, holders)| holders).copied().collect::<Vec<_>>()));
    let mut output = String::new();
    if arguments.json {
        output = serde_json::to_string_pretty(&json::of(&scan, selection))?;
        output.push('\n');
    } else {
        table::write(&mut output, &scan, arguments.parts, selection)?;
    }
    match io::stdout().write_all(output.as_bytes()) {
        // The reader has seen enough, as `head` does.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {}
        written => written?,
    }
    // The scan is worth printing all the same, because it took a while and --json lists the keys.
    if !unknown.is_empty() {
        bail!("nothing in this scan has the key {unknown:?}. --json lists the keys");
    }
    Ok(())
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
            if let Some(doing) = progress.doing() {
                eprint!("\r{found} files and folders found. {doing}\x1b[K");
            } else if measured == 0 {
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

/// Stands for a kind in the keys of large folders.
const LARGE_FOLDERS: &str = "Large folders";

/// The key of a unit, or of a large folder, that is unique in a whole scan.
fn key(kind: &str, unit: &str) -> String {
    format!("{kind}:{}", escape(unit))
}

/// The key of a part that is unique in a whole scan.
fn part_key(kind: &str, unit: &str, part: &str) -> String {
    format!("{}#{}", key(kind, unit), escape(part))
}

/// Keeps `#` for what stands between a unit and its part.
fn escape(key: &str) -> String {
    key.replace('%', "%25").replace('#', "%23")
}

/// The numbers of everything with this key. Empty if there is nothing.
fn find(scan: &Scan, wanted: &str) -> Vec<Holder> {
    for found in &scan.units {
        if key(&found.kind, &found.unit.key) == wanted {
            return found.holders().collect();
        }
        let mut parts = found.holders().zip(&found.unit.parts);
        if let Some((holder, _)) = parts.find(|(_, part)| part_key(&found.kind, &found.unit.key, &part.key) == wanted) {
            return vec![holder];
        }
    }
    let folder = scan.large_folders.iter().find(|folder| key(LARGE_FOLDERS, &folder.key) == wanted);
    folder.map(|folder| folder.holder).into_iter().collect()
}
