//! Runs a program with a time limit that also covers what the program starts.

use std::{
    io::{self, Read, Write},
    os::unix::process::CommandExt,
    process::{Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use rustix::process::{Pid, Signal, kill_process_group};

pub(crate) struct Output {
    pub(crate) status: ExitStatus,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
}

/// Runs a program to its end and gives it `input`. A helper that it leaves running counts too, because it
/// can hold the output open. After the limit all of them are killed, and there is no output.
///
/// The program doesn't get what a terminal sends, such as Ctrl-C. If that ends the scan, a question to Git
/// can still go on until it has an answer. It only reads.
pub(crate) fn run(command: &mut Command, input: Vec<u8>, limit: Duration) -> io::Result<Output> {
    let deadline = Instant::now() + limit;
    let left = || deadline.saturating_duration_since(Instant::now());
    let too_long = || io::Error::new(io::ErrorKind::TimedOut, format!("no answer after {} s", limit.as_secs_f32()));

    // Its helpers are in the same group, unless they leave it.
    let mut child =
        command.process_group(0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let group = Pid::from_child(&child);
    if let Some(mut pipe) = child.stdin.take() {
        // The program can stop reading at any time, and then it says why.
        thread::spawn(move || drop(pipe.write_all(&input)));
    }
    let (sender, receiver) = mpsc::channel();
    let pipes: [Option<Box<dyn Read + Send>>; 2] =
        [child.stdout.take().map(|pipe| Box::new(pipe) as _), child.stderr.take().map(|pipe| Box::new(pipe) as _)];
    for (at, mut pipe) in pipes.into_iter().flatten().enumerate() {
        let sender = sender.clone();
        // Nothing waits for these threads. A helper outside the group could keep them waiting forever.
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let read = pipe.read_to_end(&mut bytes).map(|_| bytes);
            drop(sender.send((at, read)));
        });
    }

    let mut finish = || {
        let mut outputs = [Vec::new(), Vec::new()];
        for _ in 0..outputs.len() {
            let (at, read) = receiver.recv_timeout(left()).map_err(|_| too_long())?;
            outputs[at] = read?;
        }
        let [stdout, stderr] = outputs;
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(Output { status, stdout, stderr });
            }
            if left().is_zero() {
                return Err(too_long());
            }
            thread::sleep(Duration::from_micros(200));
        }
    };
    let output = finish();
    if output.is_err() {
        // The group exists at least until the program is waited for, so this can't hit another one.
        let _ = kill_process_group(group, Signal::KILL);
        drop(child.wait());
    }
    output
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a failed step must stop the test")]
mod tests {
    use super::*;

    fn shell(script: &str, input: Vec<u8>, limit: Duration) -> io::Result<Output> {
        run(Command::new("sh").args(["-c", script]), input, limit)
    }

    /// Trap 21. The first script waits for its helper, and the second leaves one behind.
    #[test]
    fn the_limit_covers_helpers() {
        for script in ["sleep 60; true", "sleep 60 & echo done", "exec >&- 2>&-; sleep 60"] {
            let started = Instant::now();
            let output = shell(script, Vec::new(), Duration::from_millis(200));
            assert_eq!(output.err().unwrap().kind(), io::ErrorKind::TimedOut, "{script}");
            assert!(started.elapsed() < Duration::from_secs(10), "{script}");
        }
    }

    #[test]
    fn large_input_and_output_do_not_block_each_other() {
        let input = vec![b'x'; 4 << 20];
        let output = shell("cat; echo problem >&2; exit 3", input.clone(), Duration::from_secs(60)).unwrap();
        assert_eq!((output.stdout, output.stderr, output.status.code()), (input, b"problem\n".to_vec(), Some(3)));
        assert!(shell("exit 0", vec![b'x'; 4 << 20], Duration::from_secs(60)).unwrap().status.success());
    }
}
