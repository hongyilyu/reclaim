//! Asks GitHub about pull requests, through the user's own `gh`. It only ever reads.

use std::{
    collections::HashMap,
    env, io,
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::Duration,
};

use rayon::prelude::*;
use reclaim_core::{Disk, text};
use serde_json::Value;

use super::process::run;

pub(crate) struct GitHub {
    /// Whether a question had no answer. The next one most likely has none either.
    has_failed: AtomicBool,
}

/// A pull request that ends in exactly the commit that was asked about.
#[derive(Clone)]
pub(crate) struct PullRequest {
    pub(crate) number: u64,
    pub(crate) state: State,
    /// The branch it is for.
    pub(crate) base: String,
}

#[derive(Clone, Eq, PartialEq)]
pub(crate) enum State {
    Open,
    Closed,
    /// With the commit that has its changes, if GitHub knows it.
    Merged(Option<String>),
}

/// How long `gh` can take for one question.
const LIMIT: Duration = Duration::from_secs(30);
/// Commits in one question. GitHub gives up on a question that takes it too long.
const AT_ONCE: usize = 100;

impl GitHub {
    pub(crate) fn new() -> Self {
        Self { has_failed: AtomicBool::new(false) }
    }

    /// Finds the pull requests for these commits. `address` is where a remote is, and `place` where the
    /// project is. Anything that isn't on GitHub has none. A problem becomes a warning, once.
    pub(crate) fn pull_requests(
        &self,
        address: &str,
        commits: &[&str],
        place: &Path,
        disk: &Disk,
    ) -> HashMap<String, Vec<PullRequest>> {
        let Some((owner, name)) = repository_at(address) else { return HashMap::new() };
        let answers = commits.par_chunks(AT_ONCE).map(|commits| {
            if self.has_failed.load(Relaxed) || disk.is_cancelled() {
                return HashMap::new();
            }
            let mut found = HashMap::new();
            let question = || ask(owner, name, commits, disk.home(), &mut found);
            match disk.doing("Asking GitHub about pull requests", question) {
                Ok(true) => {}
                Ok(false) => {
                    let effect = "so the scan can't say which pull requests were merged or are still open";
                    disk.warn(Some(place), &format!("GitHub has no {owner}/{name} that you can see, {effect}"));
                }
                Err(problem) => {
                    self.has_failed.store(true, Relaxed);
                    let effect = "so the scan can't say which of them were merged or are still open";
                    disk.warn(None, &format!("GitHub couldn't be asked about all pull requests, {effect}: {problem}"));
                }
            }
            found
        });
        answers.reduce(HashMap::new, |mut all, answer| {
            all.extend(answer);
            all
        })
    }
}

/// Puts what GitHub knows about these commits into `found`, also if a part of the answer is missing. Says
/// whether the user can see the repository.
fn ask(
    owner: &str,
    name: &str,
    commits: &[&str],
    folder: &Path,
    found: &mut HashMap<String, Vec<PullRequest>>,
) -> Result<bool, String> {
    // By commit and not by branch, because a branch of the same name can be someone else's (trap 13).
    let about = |(at, commit): (usize, &&str)| {
        format!(
            "c{at}: object(oid: \"{commit}\") {{ ... on Commit {{ associatedPullRequests(first: 10) {{ nodes {{ number state baseRefName headRefOid mergeCommit {{ oid }} }} }} }} }}"
        )
    };
    let questions: Vec<_> = commits.iter().enumerate().map(about).collect();
    let query = format!(
        "query($owner: String!, $name: String!) {{ repository(owner: $owner, name: $name) {{ {} }} }}",
        questions.join(" ")
    );

    let mut command = Command::new("gh");
    // These choose another repository or another computer, or make `gh` print more than the answer.
    let others = ["GH_REPO", "GH_HOST", "GH_DEBUG", "DEBUG", "GH_FORCE_TTY", "CLICOLOR_FORCE"];
    let of_git = env::vars_os().map(|(name, _)| name).filter(|name| name.as_encoded_bytes().starts_with(b"GIT_"));
    of_git.chain(others.map(Into::into)).for_each(|name| {
        command.env_remove(name);
    });
    // Without these it can ask the user something, and it writes files of its own.
    for name in ["GH_PROMPT_DISABLED", "GH_NO_UPDATE_NOTIFIER", "GH_NO_EXTENSION_UPDATE_NOTIFIER", "NO_COLOR"] {
        command.env(name, "1");
    }
    command.env("GH_TELEMETRY", "0").current_dir(folder);
    command.args(["api", "graphql", "--hostname", "github.com"]);
    for (key, value) in [("query", &*query), ("owner", owner), ("name", name)] {
        command.args(["--raw-field", &format!("{key}={value}")]);
    }

    let output = run(&mut command, Vec::new(), LIMIT).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => "gh isn't installed".to_owned(),
        _ => error.to_string(),
    })?;
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
    let repository = answer.pointer("/data/repository");
    let is_not_found = |error: &Value| error["type"] == "NOT_FOUND";
    let errors = answer.get("errors").and_then(Value::as_array);
    if repository == Some(&Value::Null) && errors.is_some_and(|errors| errors.iter().all(is_not_found)) {
        return Ok(false);
    }
    // A question that GitHub didn't answer is no answer, and not a no.
    let mut is_complete = output.status.success() && answer.get("errors").is_none();
    for (at, commit) in commits.iter().enumerate() {
        let commit_there = repository.and_then(|repository| repository.get(format!("c{at}")));
        if commit_there == Some(&Value::Null) {
            continue;
        }
        let nodes = commit_there.and_then(|commit| commit.pointer("/associatedPullRequests/nodes")?.as_array());
        let exact = nodes.into_iter().flatten().filter(|node| node["headRefOid"] == **commit);
        let pull_requests: Option<Vec<_>> = exact.map(read).collect();
        is_complete &= nodes.is_some() && pull_requests.is_some();
        found.insert((*commit).to_owned(), pull_requests.unwrap_or_default());
    }
    if is_complete {
        return Ok(true);
    }
    let problem = String::from_utf8_lossy(&output.stderr);
    let first = problem.lines().map(str::trim).find(|line| !line.is_empty());
    let first = first.or_else(|| answer.pointer("/errors/0/message")?.as_str());
    Err(text(Path::new(first.unwrap_or("gh gave no complete answer"))))
}

fn read(node: &Value) -> Option<PullRequest> {
    let state = match node["state"].as_str()? {
        "OPEN" => State::Open,
        "MERGED" => State::Merged(node.pointer("/mergeCommit/oid").and_then(Value::as_str).map(str::to_owned)),
        _ => State::Closed,
    };
    Some(PullRequest { number: node["number"].as_u64()?, state, base: node["baseRefName"].as_str()?.to_owned() })
}

/// The owner and the name of the repository at an address, if it is on github.com.
fn repository_at(address: &str) -> Option<(&str, &str)> {
    let (host, path) = match address.split_once("://") {
        Some(("https" | "http" | "ssh" | "git", rest)) => rest.split_once('/')?,
        Some(_) => return None,
        None => address.split_once(':')?,
    };
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let host = host.split_once(':').map_or(host, |(host, _)| host);
    let path = path.trim_matches('/');
    let (owner, name) = path.strip_suffix(".git").unwrap_or(path).split_once('/')?;
    let is_name = |name: &str| {
        !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    (host.eq_ignore_ascii_case("github.com") && is_name(owner) && is_name(name)).then_some((owner, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_repositories_on_github_are_asked_about() {
        for address in [
            "https://github.com/ada/engine.git",
            "https://ada:token@GitHub.com/ada/engine/",
            "git@github.com:ada/engine.git",
            "github.com:/ada/engine",
            "ssh://git@github.com:22/ada/engine.git",
        ] {
            assert_eq!(repository_at(address), Some(("ada", "engine")), "{address}");
        }
        for address in [
            "https://example.com/ada/engine.git",
            "https://github.com.example.com/ada/engine",
            "https://example.com/github.com/ada/engine",
            "git@github.com:ada/engine\"){x}.git",
            "https://github.com/ada",
            "file://github.com/ada/engine",
            "/srv/github.com/ada/engine",
            "",
        ] {
            assert_eq!(repository_at(address), None, "{address}");
        }
    }
}
