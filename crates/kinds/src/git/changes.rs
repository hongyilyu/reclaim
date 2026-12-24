//! What commits did with files, and whether another version of a file has the same change.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::PathBuf,
};

use similar::{Algorithm, DiffTag, capture_diff_slices};

use super::{
    command::GitError,
    log::id,
    objects::{Objects, path},
};

/// What Git compares files with. It names each one with what it was before and after.
const DIFF: [&str; 6] = ["diff-tree", "-r", "-z", "--raw", "--no-renames", "--no-abbrev"];

/// A file that differs between two commits.
pub(super) struct Change {
    pub(super) path: PathBuf,
    pub(super) old: Version,
    pub(super) new: Version,
}

/// What one commit did to a file.
pub(super) struct Step {
    pub(super) commit: String,
    pub(super) change: Change,
}

#[derive(Clone, Eq, PartialEq)]
pub(super) struct Version {
    /// What it is and who may run it, or only zeros if there is nothing.
    mode: String,
    /// The object with its content.
    id: String,
}

impl Version {
    pub(super) fn is_file(&self) -> bool {
        self.mode.starts_with("100")
    }

    /// A file has it, and so has a link, which leads to a path. A submodule only names a commit.
    fn has_text(&self) -> bool {
        self.is_file() || self.mode.starts_with("120")
    }

    /// Whether something was here that isn't anymore at `later`, or is another kind of thing: a file, a link or a
    /// submodule. What there is now says nothing about what there was.
    pub(super) fn is_gone(&self, later: &Self) -> bool {
        !self.is_nothing() && self.mode.get(..3) != later.mode.get(..3)
    }

    pub(super) fn is_nothing(&self) -> bool {
        self.mode == "000000"
    }
}

impl Objects<'_> {
    /// How the files of two commits differ.
    pub(super) fn difference(&self, from: &str, to: &str) -> Result<Vec<Change>, GitError> {
        let steps = read_steps(&self.ask_for_bytes(&[&DIFF[..], &[from, to]].concat(), Vec::new())?)?;
        Ok(steps.into_iter().map(|step| step.change).collect())
    }

    /// What each of these commits did, in this order.
    pub(super) fn steps(&self, commits: &[String]) -> Result<Vec<Step>, GitError> {
        // Of a merge, this has the files that are like in none of the commits it brought together.
        let arguments = [&DIFF[..], &["-c", "--stdin", "--root"]].concat();
        read_steps(&self.ask_for_bytes(&arguments, (commits.join("\n") + "\n").into_bytes())?)
    }

    /// The files that one commit removed text from, if it added none anywhere. `step` is what it did.
    pub(super) fn only_removed_text(&self, step: &[Step]) -> Result<Vec<PathBuf>, GitError> {
        let mut files = Vec::new();
        for Step { change: Change { path, old, new }, .. } in step {
            // What is gone or became another kind of thing counts anyway.
            if !new.has_text() || old.is_gone(new) {
                continue;
            }
            let mut ids = vec![new.id.as_str()];
            ids.extend(old.has_text().then_some(old.id.as_str()));
            let contents = self.contents(&ids)?;
            let changes = word_changes(contents.get(1).map_or(&[], Vec::as_slice), &contents[0]);
            if changes.iter().any(|(word, change)| *change > 0 && word[0].is_ascii_alphanumeric()) {
                return Ok(Vec::new());
            }
            if changes.values().any(|change| *change < 0) {
                files.push(path.clone());
            }
        }
        Ok(files)
    }

    /// Whether a version of a file has a change for sure. Unlike patch IDs, this knows about spaces and about
    /// where in a file something is (trap 8). A renamed file is removed and added, so its new place has to
    /// have it.
    ///
    /// Work is only suggested if the app can show that it is there. So a no can also mean that the app can't
    /// tell, and nothing may be concluded from it.
    pub(super) fn has(&self, version: &Version, change: &Change) -> Result<bool, GitError> {
        let Change { old, new, .. } = change;
        if version == new {
            return Ok(true);
        }
        let are_files = version.is_file() && new.is_file() && (old.is_file() || old.is_nothing());
        // Who may run it is a part of the change too.
        let has_mode = new.mode == old.mode || new.mode == version.mode;
        // Most work that isn't there has a file that nobody else changed, and then nothing has to be read.
        if !are_files || !has_mode || version == old {
            return Ok(false);
        }
        let mut ids = vec![version.id.as_str(), &new.id];
        ids.extend(old.is_file().then_some(old.id.as_str()));
        let contents = self.contents(&ids)?;
        Ok(has_lines(contents.get(2).map_or(&[], Vec::as_slice), &contents[1], &contents[0]))
    }
}

/// Whether `now` has everything that changed from `old` to `new`, with the same lines around it.
///
/// That means the same changes from `old` to `now`. It isn't enough to find the new lines in `now`: if lines
/// repeat, that can be a place where nobody changed anything.
fn has_lines(old: &[u8], new: &[u8], now: &[u8]) -> bool {
    let (Some(old), Some(new), Some(now)) = (lines(old), lines(new), lines(now)) else { return false };
    let (changed, since) = (places(&old, &new), places(&old, &now));
    // What else is in `now`.
    let others = places(&new, &now).into_iter().flat_map(|place| &now[place.came]);
    let others: HashSet<_> = others.map(|line| line.trim_ascii()).collect();
    let has = |Place { gone, came }: &Place| {
        let is_same = |place: &Place| place.gone == *gone && now[place.came.clone()] == new[came.clone()];
        // A line that was removed can be back somewhere else, also with other spaces.
        let is_back = |line: &&[u8]| has_words(line) && others.contains(line.trim_ascii());
        since.iter().any(is_same) && !old[gone.clone()].iter().any(is_back)
    };
    // Without any place, an empty file is new.
    !changed.is_empty() && changed.iter().all(has)
}

/// The lines of a file, unless it isn't text. This is how Git decides that.
fn lines(content: &[u8]) -> Option<Vec<&[u8]>> {
    let is_text = !content.iter().take(8000).any(|byte| *byte == 0);
    is_text.then(|| content.split(|byte| *byte == b'\n').collect())
}

/// A brace or an empty line fits anywhere, so it doesn't tell where it is from.
fn has_words(line: &[u8]) -> bool {
    line.iter().any(|byte| byte.is_ascii_alphanumeric() || !byte.is_ascii())
}

/// How much more or less often each word is in a text than before, and each other byte but spaces.
///
/// A word is a run of ASCII letters and digits. Only those count as added text, because outside of ASCII many signs
/// aren't text, and nothing says which encoding a file has. Something that is gone counts whatever it was.
fn word_changes<'a>(old: &'a [u8], new: &'a [u8]) -> HashMap<&'a [u8], i64> {
    let mut changes = HashMap::new();
    for (text, change) in [(old, -1), (new, 1)] {
        let words = text.chunk_by(|one, other| one.is_ascii_alphanumeric() && other.is_ascii_alphanumeric());
        for word in words.filter(|word| !word[0].is_ascii_whitespace()) {
            *changes.entry(word).or_default() += change;
        }
    }
    changes
}

/// A place where two texts differ.
struct Place {
    /// The lines that only the first one has.
    gone: Range<usize>,
    /// Those that the second one has instead.
    came: Range<usize>,
}

fn places(from: &[&[u8]], to: &[&[u8]]) -> Vec<Place> {
    // This one goes by the lines that are there only once, so it takes fewer blocks for each other.
    let steps = capture_diff_slices(Algorithm::Patience, from, to).into_iter();
    let steps = steps.filter(|step| step.tag() != DiffTag::Equal);
    steps.map(|step| Place { gone: step.old_range(), came: step.new_range() }).collect()
}

/// Reads the changes of each commit, which come after its name. Without `--stdin` Git doesn't name any.
fn read_steps(output: &[u8]) -> Result<Vec<Step>, GitError> {
    let mut fields = output.split(|byte| *byte == 0);
    let (mut steps, mut commit) = (Vec::new(), String::new());
    while let Some(field) = fields.next() {
        if let Some(name) = id(field) {
            commit = name;
        } else if let Some(name) = fields.next() {
            steps.push(Step { commit: commit.clone(), change: read_change(field, name)? });
        }
    }
    Ok(steps)
}

/// Reads `:100644 100755 <id> <id> M`, which comes before the path. A merge has a colon, a mode and an id
/// more for each further commit that it brought together, and the first of those is what counts here.
fn read_change(details: &[u8], name: &[u8]) -> Result<Change, GitError> {
    let details = String::from_utf8_lossy(details);
    let fields = details.trim_start_matches(':');
    let before = details.len() - fields.len();
    let fields: Vec<_> = fields.split(' ').collect();
    let version = |at: usize| {
        let (mode, id) = (*fields.get(at)?, *fields.get(before + 1 + at)?);
        Some(Version { mode: mode.to_owned(), id: id.to_owned() })
    };
    let (Some(old), Some(new)) = (version(0), version(before)) else {
        return Err(GitError::Failed(format!("the app doesn't understand its answer {details:?}")));
    };
    Ok(Change { path: path(name).to_path_buf(), old, new })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every way in which a change can be there or not. Only a certain yes counts.
    #[test]
    fn a_change_is_only_there_if_all_of_it_is_in_its_place() {
        const TEN: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";
        let ten = format!("top\n{TEN}end\n");
        let rows = [
            // The same, or changed somewhere else.
            ("a\nb\nc\n", "a\nB\nc\n", "a\nB\nc\n", true),
            ("a\nb\nc\nd\n", "a\nB\nc\nd\n", "a\nB\nc\nd\ne\n", true),
            ("top\nend\n", &ten, &format!("new\n{ten}"), true),
            ("f\nx\n}\n\ng\nx\n}\n", "f\nx\n}\n", "h\ny\n}\n\nf\nx\n}\n", true),
            // The line changed again, or the one next to it did.
            ("a\nb\nc\n", "a\nB\nc\n", "a\nBB\nc\n", false),
            ("a\nb\nc\n", "a\nB\nc\n", "a\nB\nC\n", false),
            // Only a part of what was added is left, and then one of ten equal lines.
            ("top\nend\n", &ten, "top\n1\n2\n3\n4\n5\n6\nend\n", false),
            ("top\nend\n", &ten, "top\n1\n2\n3\n4\n5\nend\n", false),
            ("top\nend\n", "top\nsame\nsame\nsame\nend\n", "top\nsame\nend\n", false),
            ("a\nold\nb\n", "a\nb\n", "A\nb\n", false),
            // Something else is there, with a line that both have.
            ("a\nend\n", "a\nend\nb\n1\nend\n", "a\nend\nc\n2\nend\n", false),
            // An empty file that is new, or gone.
            ("", "", "a\n", false),
            // Back to what it was, also beside another change, and also only one of two lines.
            ("a\nb\nc\n", "a\nB\nc\n", "a\nb\nc\nd\n", false),
            ("a\nb\nc\n", "a\nB\nc\n", "a\nb\nC\n", false),
            ("a\nb\ne\n", "c\nd\ne\n", "a\nd\ne\n", false),
            ("top\nend\n", &ten, "top\nend\nmore\n", false),
            ("top\nold\nend\n", "top\nend\n", "top\nold\nend\nmore\n", false),
            // The same line is somewhere else.
            ("x\n1\ny\nz\n1\n", "x\n3\ny\nz\n1\n", "x\n1\ny\nz\n3\n", false),
            // The same in another script, only with marks, and somewhere else in the file.
            ("a\nдва\nc\n", "a\nтри\nc\n", "a\nдва\nC\n", false),
            ("a\n  b\nc\n", "a\nB\nc\n", "a\nb\nC\n", false),
            ("a\n---\nc\n", "a\n***\nc\n", "a\n---\nC\n", false),
            ("a\nold\nb\nc\nd\n", "a\nb\nc\nd\n", "a\nb\nc\nold\nd\n", false),
            // Never there, but another block has the same lines.
            ("a\nx\ny\nb\nx\ny\nc\n", "a\nx\ny\nc\n", "A\nx\ny\nb\nx\ny\nc\n", false),
            ("a\nx\ny\nz\n", "a\nx\nnew\ny\nz\n", "b\nx\nnew\ny\nz\na\nx\ny\nz\n", false),
            ("f\nx\n}\n\ng\nx\n}\n", "f\n}\n\ng\nx\n}\n", "f\nx\n}\n\n", false),
            ("f\nx\n}\n\ng\nx\n}\n", "f\nx\nnew\n\ng\nx\n}\n", "f\nx\n}\n\nnew\nx\n}\n", false),
            ("f\ny\n}\n\ng\ny\n}\n", "f\n}\n\ng\ny\n}\n", "h\nx\n}\n\nf\ny\n}\n\n", false),
            // Only a brace or an empty line is left, and those fit anywhere.
            ("top\nend\n", "top\na {\n  1\n}\nend\n", "top\nb {\n  2\n}\nend\n", false),
            ("top\nend\n", "top\n\n1\n2\nend\n", "top\n\nend\nlast\n", false),
            // It changed a line and added more, and those are gone.
            ("top\na\nend\n", "top\nb\n1\n2\nend\n", "top\nc\nend\n", false),
            // Something else is there.
            ("top\nend\n", &ten, "top\nother\nend\n", false),
            ("top\nend\n", "top\nadded\nend\n", "top\nother\nend\n", false),
            // Not text.
            ("a\0", "b\0", "c\0", false),
        ];
        for (old, new, now, expected) in rows {
            let has = has_lines(old.as_bytes(), new.as_bytes(), now.as_bytes());
            assert_eq!(has, expected, "{old:?} became {new:?}, and then {now:?}");
        }
    }

    /// Blocks that look alike, where a comparison can take one for another (trap 8). The default branch made
    /// one other change, and never got the work.
    #[test]
    fn work_that_is_not_there_is_never_found() {
        let block = |name: usize| [format!("fn f{name}() {{"), "  same".to_owned(), "}".to_owned(), String::new()];
        let join = |lines: &[String]| (lines.join("\n") + "\nend\n").into_bytes();
        let lines: Vec<String> = (0..4).flat_map(block).collect();
        let without = |from: usize, count: usize| [&lines[..from], &lines[from + count..]].concat();
        let with = |at: usize, more: &[String]| [&lines[..at], more, &lines[at..]].concat();
        let mut works = Vec::new();
        for at in 0..=lines.len() {
            works.push(with(at, &block(9)));
            works.push(with(at, &["  new".to_owned()]));
            works.push(with(at, &["  same".to_owned()]));
            // A block like the others, but with the new line in it.
            let [first, second, third, fourth] = block(9);
            works.push(with(at, &[first, second, "  new".to_owned(), third, fourth]));
            if at + 4 <= lines.len() {
                works.push(without(at, 4));
                works.push(without(at, 1));
            }
        }
        let old = join(&lines);
        let mut compared = 0;
        for (number, work) in works.iter().enumerate() {
            for (other, now) in works.iter().enumerate() {
                // The same text can come from two of these, and then the work is there.
                if number != other && work != now {
                    assert!(!has_lines(&old, &join(work), &join(now)), "{work:?}, but there is {now:?}");
                    compared += 1;
                }
            }
        }
        assert!(compared > 5000, "{compared}");
    }
}
