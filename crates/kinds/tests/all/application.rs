//! Adding a kind takes one file with the kind, and one entry in a list. This one is shaped like an
//! application, which is found in a different way from everything else.

use crate::fixture::{Fixture, OWNER, STRANGER};
use reclaim_core::{Action, Disk, Finding, Kind, Noun, Part, Rank, Step, Unit, Words};

struct Applications;

impl Kind for Applications {
    fn name(&self) -> &'static str {
        "Applications"
    }

    fn words(&self) -> Words {
        Words {
            unit: Noun::new("program", "programs"),
            share_of: "Of program",
            suggested: None,
            your_call: "You may still be signed in.",
            grows_back: "Pages",
            grows_back_when: "Comes back when you open them.",
        }
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let part = |key: &str, paths: &[&str], finding| Part {
            key: key.to_owned(),
            name: key.to_owned(),
            what: Noun::new("folder", "folders"),
            evidence: None,
            rank: Rank::Application,
            paths: paths.iter().map(|path| disk.home().join(path)).collect(),
            last_used: None,
            finding,
        };
        vec![Unit {
            key: "editor".to_owned(),
            name: "Editor".to_owned(),
            place: None,
            parts: vec![
                part("program", &[".local/bin/editor"], None),
                part("data", &[".local/share/editor", ".config/editor"], None),
                part("cache", &[".cache/editor"], Some(Finding::GrowsBack)),
                part("account", &[], Some(Finding::YourCall(vec!["You are signed in".to_owned()]))),
            ],
        }]
    }

    fn actions(&self, selected: &[Part]) -> Vec<Action> {
        let is_cache = selected.iter().all(|part| part.key == "cache");
        let clear = Action { key: "clear".to_owned(), name: "Clear the cache".to_owned() };
        is_cache.then_some(clear).into_iter().collect()
    }

    fn steps(&self, _: &Action, selected: &[Part]) -> Vec<Step> {
        selected
            .iter()
            .flat_map(|part| &part.paths)
            .filter(|path| path.exists())
            .cloned()
            .map(Step::RemoveFolder)
            .collect()
    }
}

fn fixture() -> Fixture {
    let fixture = Fixture::new();
    fixture.fill("home/.local/bin/editor", 1);
    fixture.fill("home/.local/bin/other", 2);
    fixture.fill("home/.local/share/editor/database", 4);
    fixture.fill("home/.config/editor/history", 8);
    // A plugin that the application downloaded, with its history.
    fixture.repository("home/.local/share/editor/plugins/one", STRANGER);
    fixture.fill("home/.local/share/editor/plugins/one/file", 64);
    fixture.fill("home/.local/share/editor/plugins/one/.git/objects/pack/pack", 128);
    fixture.fill("home/.cache/editor/pages", 16);
    fixture.repository("home/dev/app", OWNER);
    fixture.git("home/dev/app", &["worktree", "add", "--quiet", "-b", "side", "../../.local/share/editor/side"]);
    fixture.fill("home/.local/share/editor/side/file", 32);
    fixture
}

#[test]
fn a_new_kind_works_beside_the_others() {
    let fixture = fixture();
    let found = fixture.scan_folder("", &[reclaim_kinds::ALL, &[&Applications]].concat());
    assert_eq!(found.units("Applications"), ["editor"]);
    assert_eq!(found.sizes("editor"), ["program: 1", "data: 204", "cache: 16"]);
    assert_eq!(found.part("editor", "account").paths, [""; 0].map(std::path::PathBuf::from));
    assert_eq!(found.sizes("home/dev/app"), ["worktree:home/.local/share/editor/side: 32"]);
    assert_eq!(found.everything_else(), 2);
    let unit = found.scan.units.iter().find(|found| found.unit.key == "editor").unwrap();
    assert_eq!((unit.words.unit.count(2), unit.words.grows_back), ("2 programs".to_owned(), "Pages"));
}

#[test]
fn an_action_returns_steps_and_changes_nothing() {
    let fixture = fixture();
    let found = fixture.scan_folder("", &[&Applications]);
    let selected = [found.part("editor", "cache").clone()];
    let before = fixture.state();

    let actions = Applications.actions(&selected);
    assert_eq!(actions.len(), 1);
    let steps = Applications.steps(&actions[0], &selected);
    assert_eq!(steps, [Step::RemoveFolder(fixture.path("home/.cache/editor"))]);
    assert_eq!(fixture.state(), before);
    assert_eq!(Applications.actions(&[found.part("editor", "data").clone()]), []);
}
