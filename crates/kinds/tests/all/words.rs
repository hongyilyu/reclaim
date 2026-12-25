//! Every kind says how to talk about its units, and every part says what it is.

use std::{collections::BTreeSet, fs, os::unix::fs::PermissionsExt};

use reclaim_core::Kind;
use reclaim_kinds::{
    ALL,
    applications::{OnLinux, OnMacos},
};

use crate::fixture::{Fixture, OWNER};

#[test]
fn every_kind_brings_its_own_words() {
    let others: [&dyn Kind; 2] = [&OnLinux { root: "/" }, &OnMacos { root: "/" }];
    for kind in ALL.iter().copied().chain(others) {
        let words = kind.words();
        let said = [words.share_of, words.your_call, words.grows_back, words.grows_back_when];
        let said = said.into_iter().chain(words.suggested).chain([&*words.unit.one, &words.unit.many]);
        assert_eq!(said.filter(|word| word.is_empty()).count(), 0, "{}", kind.name());
    }
    let names: BTreeSet<_> = ALL.iter().map(|kind| kind.name()).collect();
    assert_eq!(names.len(), ALL.len());
}

#[test]
fn every_part_says_what_it_is() {
    let fixture = Fixture::new();
    fixture.fill("home/.npm/package", 1);
    fixture.fill("home/.local/share/editor/database", 1);
    fixture.fill("home/.cache/editor/pages", 1);
    fixture.fill("home/.local/bin/editor", 1);
    fs::set_permissions(fixture.path("home/.local/bin/editor"), fs::Permissions::from_mode(0o755)).unwrap();
    fixture.repository("home/dev/app", OWNER);
    fixture.git("home/dev/app", &["worktree", "add", "--quiet", "-b", "side", "../side"]);
    fixture.cargo_target("home/dev/app/target", 1);
    let found = fixture.on_linux();
    let parts = found.scan.units.iter().flat_map(|unit| &unit.unit.parts);
    let said: BTreeSet<_> = parts.map(|part| part.what.one.as_ref()).collect();
    let expected =
        ["branch", "build output", "cache", "data folder", "history", "main checkout", "program", "worktree"];
    assert_eq!(said, expected.into());

    let is_cleared = |kind: &str| found.scan.units.iter().find(|unit| unit.kind == kind).unwrap().can_be_cleared;
    assert_eq!(["Git projects", "Package caches", "Applications"].map(is_cleared), [true, true, false]);
}
