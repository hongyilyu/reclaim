//! Says what is known about each branch and worktree of a repository, and which of them are finished.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    io,
    path::{Path, PathBuf},
};

use rayon::prelude::*;
use reclaim_core::{Disk, Finding, Noun, Part, Rank, text};

use super::{
    command::{GitError, ask, no_answer},
    contents::{hidden_edits, hidden_losses, known_losses},
    github::{GitHub, PullRequest, State},
    landed::{Judge, Verdict},
    log::{Log, time},
    objects::Scratch,
    private,
    reasons::short,
    refs::{Branch, DefaultBranch, Head, Refs, head, taken_for_now},
    repository::{Checkout, Repository},
};

/// What all repositories are examined with.
pub(crate) struct Tools {
    /// A place to compare work in, or why there is none.
    scratch: Result<Scratch, String>,
    github: GitHub,
}

/// What is known about the work in a repository.
pub(crate) struct Known {
    /// About each checkout, in the same order. The main one is where the project is, so nothing is said
    /// about it.
    pub(crate) checkouts: Vec<Option<Finding>>,
    pub(crate) branches: Vec<Part>,
}

impl Tools {
    pub(crate) fn new() -> Self {
        let problem = |error| format!("The app needs a temporary folder to compare files, and can't have one: {error}");
        Self { scratch: Scratch::new().map_err(problem), github: GitHub::new() }
    }

    fn judge<'a>(&self, repository: &Repository, refs: &'a Refs, disk: &'a Disk) -> Result<Judge<'a>, String> {
        if refs.commits.iter().any(|commit| commit.len() > 40) {
            return Err("Its commits have SHA-256 names, and the app can't compare those".to_owned());
        }
        let objects = self.scratch.as_ref().map_err(Clone::clone)?.objects(&repository.git_folder);
        let defaults = if repository.git_folder.join("shallow").exists() {
            Err("Only the latest part of the history is on this disk, so the app can't compare it")
        } else if !refs.defaults.is_empty() {
            Ok(&refs.defaults[..])
        } else if refs.has_remote {
            Err("Git doesn't know the default branch of its remote here, so the app can't tell what was merged")
        } else {
            Err("The app can't tell which branch is the default one")
        };
        Ok(Judge { objects, defaults, disk })
    }
}

pub(crate) fn examine(repository: &Repository, tools: &Tools, disk: &Disk) -> Known {
    let refs = match Refs::read(repository) {
        Ok(refs) => refs,
        Err(error) => {
            let reason = no_answer("which branches there are", &error);
            // Without Git this is so for every project, and there is a warning about that already.
            if !matches!(&error, GitError::System(error) if error.kind() == io::ErrorKind::NotFound) {
                disk.warn(Some(repository.place()), &format!("The branches of this project aren't listed. {reason}"));
            }
            let finding = |checkout: &Checkout| {
                let losses =
                    find_losses(checkout, repository, disk, |named| (!named.is_empty()).then(|| UNKNOWN.to_owned()));
                Finding::YourCall([reason.clone()].into_iter().chain(losses).collect())
            };
            let finding = |checkout: &Checkout| checkout.is_linked.then(|| finding(checkout));
            return Known { checkouts: repository.checkouts.par_iter().map(finding).collect(), branches: Vec::new() };
        }
    };
    let logs: Vec<_> =
        repository.checkouts.iter().map(|checkout| Log::read(&checkout.git_folder.join("logs/HEAD"))).collect();
    // One for each branch in the same order, and then those that only a checkout has.
    let mut tips = Vec::new();
    for branch in &refs.branches {
        let is_default = refs.is_default(branch);
        tips.push(Tip { commit: branch.commit.clone(), log: branch.log.as_ref(), is_default });
    }
    let mut checked_out = Vec::new();
    for (checkout, log) in repository.checkouts.iter().zip(&logs) {
        checked_out.push(match head(checkout) {
            Some(Head::Branch(name)) => refs.branches.iter().position(|branch| branch.name == name),
            Some(Head::Commit(commit)) => {
                tips.push(Tip { commit, log: log.as_ref(), is_default: false });
                Some(tips.len() - 1)
            }
            None => None,
        });
    }

    let examined = Examined { repository, refs: &refs, judge: tools.judge(repository, &refs, disk), tools, disk };
    let verdicts = examined.verdicts(&tips);
    let about_checkout = |(checkout, tip): (&Checkout, &Option<usize>)| {
        checkout.is_linked.then(|| examined.worktree(checkout, tip.map(|at| (tips[at].commit.as_str(), &verdicts[at]))))
    };
    let checkouts: Vec<_> = repository.checkouts.par_iter().zip(&checked_out).map(about_checkout).collect();
    let taken = taken_for_now(&repository.git_folder).map_err(|error| error.to_string());
    let branches = refs.branches.iter().zip(&verdicts).enumerate().map(|(at, (branch, about))| {
        let using = repository.checkouts.iter().zip(&checkouts).zip(&checked_out).filter(|(_, tip)| **tip == Some(at));
        let using: Vec<_> = using.map(|(checkout, _)| checkout).collect();
        let name = text(&branch.name);
        Part {
            key: format!("branch:{name}"),
            name: format!("Branch {name}"),
            what: Noun::new("branch", "branches"),
            evidence: None,
            rank: Rank::Project,
            paths: Vec::new(),
            last_used: branch.log.as_ref().and_then(Log::last_used).max(branch.committed.and_then(time)),
            finding: Some(about_branch(branch, about, &using, &taken)),
        }
    });
    Known { branches: branches.collect(), checkouts }
}

const STOPPED: &str = "The scan was stopped";
const UNKNOWN: &str = "The app can't tell whether clearing this would lose commits";

/// The last commit of a branch or of a checkout.
struct Tip<'a> {
    commit: String,
    /// Of the branch, or of the checkout if it has none.
    log: Option<&'a Log>,
    is_default: bool,
}

/// What is known about what led to a commit.
struct About {
    verdict: Verdict,
    /// What GitHub says about it, if Git can't show that it is finished.
    pull_request: Option<String>,
    /// What clearing it would lose besides the work itself.
    loss: Option<String>,
}

struct Examined<'a> {
    repository: &'a Repository,
    refs: &'a Refs,
    judge: Result<Judge<'a>, String>,
    tools: &'a Tools,
    disk: &'a Disk<'a>,
}

impl Examined<'_> {
    /// Whether each one is finished. GitHub is only asked about what Git can't find (4), once for all.
    fn verdicts(&self, tips: &[Tip]) -> Vec<About> {
        let first = tips.par_iter().map(|tip| match &self.judge {
            _ if tip.is_default => {
                let is_certain =
                    self.refs.defaults.iter().map(|default| &default.branch).collect::<HashSet<_>>().len() == 1;
                Verdict::Unclear(
                    if is_certain { "It is the default branch" } else { "It can be the default branch" }.to_owned(),
                )
            }
            _ if self.disk.is_cancelled() => Verdict::Unclear(STOPPED.to_owned()),
            Ok(judge) => judge.judge(&tip.commit, tip.log),
            Err(reason) => Verdict::Unclear(reason.clone()),
        });
        let first: Vec<_> = first.collect();
        let open = tips.iter().zip(&first).filter(|(_, verdict)| matches!(verdict, Verdict::Open(_)));
        let pull_requests = self.pull_requests(&open.map(|(tip, _)| tip.commit.as_str()).collect());
        let about = tips.par_iter().zip(first).map(|(tip, verdict)| {
            let found = pull_requests.get(&tip.commit);
            let pull_request = found.and_then(|found| about_pull_request(found, self.judge.as_ref().ok()?));
            // The checks that guard a suggestion tell the user something useful about anything else too (60).
            let loss = tip.log.and_then(|log| match &log.problem {
                Some(problem) => Some(unreadable(problem)),
                None => self.lost(Some(&tip.commit), &log.commits().map(str::to_owned).collect()),
            });
            About { verdict, pull_request, loss }
        });
        about.collect()
    }

    fn pull_requests(&self, commits: &HashSet<&str>) -> HashMap<String, Vec<PullRequest>> {
        let commits: Vec<_> = commits.iter().copied().collect();
        let mut found = HashMap::new();
        if commits.is_empty() {
            return found;
        }
        let remotes: HashSet<_> = self.refs.defaults.iter().filter_map(|default| default.remote.as_ref()).collect();
        for remote in remotes {
            // Git's answer is the address it uses, and the settings can have another one.
            let arguments = ["remote".as_ref(), "get-url".as_ref(), remote.as_os_str()];
            let Ok(address) = ask(self.repository, &arguments) else { continue };
            let address = String::from_utf8_lossy(&address);
            let place = self.repository.place();
            found.extend(self.tools.github.pull_requests(address.trim(), &commits, place, self.disk));
        }
        found
    }

    /// What clearing a part would lose of the commits that only it names, besides `commit`, its last one (trap 7).
    fn lost(&self, commit: Option<&str>, named: &HashSet<String>) -> Option<String> {
        let kept: HashSet<_> = self.refs.commits.iter().map(String::as_str).chain(commit).collect();
        let Ok(judge) = &self.judge else {
            return named.iter().any(|id| !kept.contains(id.as_str())).then(|| UNKNOWN.to_owned());
        };
        match judge.would_lose(&named.iter().map(String::as_str).collect(), &kept) {
            Ok(None) => None,
            Ok(Some(lost)) => Some(format!(
                "Something older or dropped isn't on any branch, such as {}, and clearing this can lose it",
                short(&lost)
            )),
            Err(error) => Some(no_answer("whether older commits would be lost", &error)),
        }
    }

    /// Whether a worktree's last commit goes with it. That is so if it has no branch, unless the default branch has
    /// everything that the commit changed. Hardly anybody expects to lose a commit with a worktree.
    fn lost_tip(&self, commit: &str) -> Option<String> {
        let kept: HashSet<_> = self.refs.commits.iter().map(String::as_str).collect();
        // Most have a branch, and then there is no question.
        if kept.contains(commit) {
            return None;
        }
        let Ok(judge) = &self.judge else { return Some(UNKNOWN.to_owned()) };
        match judge.would_lose(&BTreeSet::from([commit]), &kept) {
            Ok(None) => None,
            Ok(Some(_)) => {
                let commit = short(commit);
                Some(format!("No branch or tag leads to its last commit, {commit}, and clearing this can lose it"))
            }
            Err(error) => Some(no_answer("whether its last commit would be lost", &error)),
        }
    }

    /// `tip` is the commit that the worktree has with what is known about it, unless there is none.
    fn worktree(&self, worktree: &Checkout, tip: Option<(&str, &About)>) -> Finding {
        let mut reasons = match tip {
            Some((_, about)) => about.words(),
            None => vec!["It has no commit, or the app couldn't read which one".to_owned()],
        };
        let commit = tip.map(|(commit, _)| commit);
        let mut losses = find_losses(worktree, self.repository, self.disk, |named| self.lost(commit, named));
        let lost_tip = commit.and_then(|commit| self.lost_tip(commit)).filter(|loss| !losses.contains(loss));
        losses.splice(0..0, lost_tip);
        if tip.is_some_and(|(_, about)| about.is_finished()) && losses.is_empty() {
            losses.extend(
                hidden_edits(worktree).unwrap_or_else(|error| Some(no_answer("whether it has other changes", &error))),
            );
            if losses.is_empty() {
                reasons.push("Every file in it is in Git, is a copy or a link, or grows back".to_owned());
                return Finding::Suggested(reasons);
            }
        }
        // The log of the branch and that of the worktree can name the same commit.
        losses.retain(|loss| !reasons.contains(loss));
        Finding::YourCall(reasons.into_iter().chain(losses).collect())
    }
}

/// Everything that removing a worktree would lose. `lost` says what of the commits that only it names.
fn find_losses(
    worktree: &Checkout,
    repository: &Repository,
    disk: &Disk,
    lost: impl Fn(&HashSet<String>) -> Option<String>,
) -> Vec<String> {
    let mut losses = known_losses(worktree);
    losses.extend(match private::named_by(worktree) {
        Ok(named) => lost(&named),
        Err(problem) => Some(unreadable(&problem)),
    });
    // This goes through all of it.
    losses.extend(if disk.is_cancelled() {
        vec![STOPPED.to_owned()]
    } else {
        let main = repository.checkouts.iter().find(|checkout| !checkout.is_linked);
        hidden_losses(worktree, main).unwrap_or_else(|error| vec![no_answer("whether it has other files", &error)])
    });
    losses
}

impl About {
    fn is_finished(&self) -> bool {
        matches!(self.verdict, Verdict::Finished(_)) && self.loss.is_none()
    }

    fn words(&self) -> Vec<String> {
        let (Verdict::Finished(reason) | Verdict::Open(reason) | Verdict::Unclear(reason)) = &self.verdict;
        self.pull_request.iter().chain([reason]).chain(&self.loss).cloned().collect()
    }
}

fn unreadable(problem: &str) -> String {
    format!("Git's record of its older commits couldn't be read: {problem}")
}

/// `using` are the checkouts that have the branch, with what is known about them. Deleting it would leave
/// them without one, and so it would for a rebase that has `taken` it.
fn about_branch(
    branch: &Branch,
    about: &About,
    using: &[(&Checkout, &Option<Finding>)],
    taken: &Result<HashSet<PathBuf>, String>,
) -> Finding {
    let mut reasons = about.words();
    if !about.is_finished() {
        return Finding::YourCall(reasons);
    }
    let taken = match taken {
        Ok(taken) => taken.contains(&branch.name).then(|| "A rebase or a bisect that isn't finished has it".to_owned()),
        Err(problem) => {
            Some(format!("The app can't tell whether a rebase or a bisect that isn't finished has it: {problem}"))
        }
    };
    if let Some(taken) = taken {
        reasons.push(taken);
        return Finding::YourCall(reasons);
    }
    let problem = match using.iter().find(|(_, finding)| !matches!(finding, Some(Finding::Suggested(_)))) {
        Some((_, None)) => "The main checkout has it".to_owned(),
        Some((worktree, Some(_))) => {
            format!("The worktree at {} has it, and that is your call", text(&worktree.path))
        }
        None => match &branch.checked_out {
            Some(place) if using.is_empty() => {
                format!("A worktree has it that is gone or wasn't scanned: {}", text(place))
            }
            _ => return Finding::Suggested(reasons),
        },
    };
    reasons.push(problem);
    Finding::YourCall(reasons)
}

/// What the pull requests that end in a commit say about it. The most telling one comes first.
fn about_pull_request(found: &[PullRequest], judge: &Judge) -> Option<String> {
    let default = |pull_request: &PullRequest| {
        judge.defaults.unwrap_or_default().iter().find(|default| default.branch == Path::new(&pull_request.base))
    };
    let landed = found.iter().find_map(|found| match &found.state {
        State::Merged(commit) => Some((found, default(found)?, commit)),
        _ => None,
    });
    if let Some((PullRequest { number, .. }, DefaultBranch { name, .. }, commit)) = landed {
        let is_here = commit.as_ref().is_some_and(|commit| judge.objects.ask(&["cat-file", "-e", commit]).is_ok());
        return Some(if is_here {
            format!("Pull request #{number} was merged into {name}")
        } else {
            format!("Pull request #{number} was merged, and {name} on this disk doesn't have it yet. Fetching gets it")
        });
    }
    let open = found.iter().find(|found| found.state == State::Open);
    let PullRequest { number, state, base } = open.or(found.first())?;
    Some(match state {
        State::Open => format!("Pull request #{number} is still open"),
        State::Closed => format!("Pull request #{number} was closed without being merged"),
        State::Merged(_) => {
            format!("Pull request #{number} was merged into {}, which isn't the default branch", text(Path::new(base)))
        }
    })
}
