//! Package caches, and what counts as build output.

use crate::fixture::{Fixture, OWNER};
use reclaim_core::{Finding, Freed};

#[test]
fn the_tools_of_a_language_are_one_unit() {
    let fixture = Fixture::new();
    let folders = if cfg!(target_os = "macos") {
        [".npm", "Library/Caches/Yarn", "Library/pnpm/store", ".bun/install/cache", ".cargo/registry", ".cache/uv"]
    } else {
        [".npm", ".cache/yarn", ".local/share/pnpm/store", ".bun/install/cache", ".cargo/registry", ".cache/uv"]
    };
    for folder in folders {
        fixture.fill(&format!("home/{folder}/file"), 1);
    }
    fixture.fill("home/.cargo/bin/tool", 1);

    let found = fixture.scan();
    assert_eq!(found.units("Package caches"), ["Node", "Python", "Rust"]);
    assert_eq!(found.sizes("Node"), ["cache:npm: 1", "cache:Yarn: 1", "cache:pnpm: 1", "cache:Bun: 1"]);
    assert_eq!(found.sizes("Rust"), ["cache:Cargo: 1"]);
    assert_eq!(found.sizes("Python"), ["cache:uv: 1"]);
    assert_eq!(found.part("Node", "cache:npm").finding, Some(Finding::GrowsBack));
    assert_eq!(found.everything_else(), 1);
}

#[test]
fn build_output_belongs_to_its_project_and_otherwise_to_nobody() {
    let fixture = Fixture::new();
    for folder in ["app", "loose"] {
        fixture.cargo_target(&format!("{folder}/target"), 1);
        fixture.write(&format!("{folder}/package.json"), "{}");
        fixture.fill(&format!("{folder}/node_modules/one/file"), 2);
        fixture.write(&format!("{folder}/node_modules/one/package.json"), "{}");
        fixture.fill(&format!("{folder}/node_modules/one/node_modules/two/file"), 4);
        fixture.write(&format!("{folder}/requirements.txt"), "");
        fixture.write(&format!("{folder}/.venv/pyvenv.cfg"), "");
        fixture.fill(&format!("{folder}/.venv/lib/file"), 8);
    }
    fixture.write("app/packages/inner/package.json", "{}");
    fixture.fill("app/packages/inner/node_modules/three/file", 16);
    fixture.repository("app", OWNER);

    let found = fixture.scan();
    assert_eq!(found.sizes("app"), ["build:Node:app: 22", "build:Python:app: 8", "build:Rust:app: 1"]);
    assert_eq!(found.part("app", "build:Rust:app").finding, Some(Finding::GrowsBack));
    assert_eq!(found.units("Package caches"), [""; 0]);
    assert_eq!(found.everything_else(), 6 + 8 + 1);
}

/// Trap 5.
#[test]
fn a_name_alone_does_not_make_build_output() {
    let fixture = Fixture::new();
    for folder in ["target", "build", "node_modules", ".next"] {
        fixture.fill(&format!("app/{folder}/file"), 1);
    }
    fixture.write("app/Cargo.toml", "");
    // Tagged as a cache, but not by Cargo.
    fixture.write("app/target/CACHEDIR.TAG", "Signature: 8a477f597d28d172789f06886806bc55\n");
    fixture.repository("app", OWNER);
    // An installed program, which nothing recreates.
    fixture.write("home/.local/pipx/venvs/tool/pyvenv.cfg", "");
    fixture.fill("home/.local/pipx/venvs/tool/lib/file", 1);

    let found = fixture.scan();
    assert_eq!(found.sizes("app"), ["worktree:app: 4"]);
    assert_eq!(found.units("Package caches"), [""; 0]);
    assert_eq!(found.everything_else(), 1);
}

#[test]
fn a_cache_tag_can_have_a_long_text() {
    let fixture = Fixture::new();
    fixture.cargo_target("app/target", 1);
    let tag = fixture.path("app/target/CACHEDIR.TAG");
    std::fs::write(&tag, std::fs::read_to_string(&tag).unwrap() + &"# more\n".repeat(20_000)).unwrap();
    fixture.repository("app", OWNER);
    assert_eq!(fixture.scan().sizes("app"), ["build:Rust:app: 1"]);
}

/// Reading a pipe would wait forever for someone to write to it.
#[test]
fn a_sign_that_is_not_a_file_is_ignored() {
    let fixture = Fixture::new();
    for (folder, sign) in [("app/target", "CACHEDIR.TAG"), ("app/nested", ".git")] {
        fixture.fill(&format!("{folder}/file"), 1);
        let pipe = fixture.path(folder).join(sign);
        assert!(std::process::Command::new("mkfifo").arg(pipe).status().unwrap().success());
    }
    fixture.write("app/requirements.txt", "");
    fixture.fill("app/.venv/pyvenv.cfg/file", 1);
    fixture.repository("app", OWNER);
    assert_eq!(fixture.scan().sizes("app"), ["worktree:app: 3"]);
}

#[test]
fn build_output_inside_a_cache_belongs_to_the_cache() {
    let fixture = Fixture::new();
    fixture.write("home/.npm/_npx/1/package.json", "{}");
    fixture.fill("home/.npm/_npx/1/node_modules/file", 2);
    assert_eq!(fixture.scan().sizes("Node"), ["cache:npm: 2"]);
}

#[test]
fn a_package_linked_into_a_project_counts_under_the_cache() {
    let fixture = Fixture::new();
    let store = "home/.bun/install/cache/package";
    fixture.fill(store, 2);
    fixture.write("app/package.json", "{}");
    fixture.write("app/node_modules/own", "");
    std::fs::hard_link(fixture.path(store), fixture.path("app/node_modules/package")).unwrap();
    fixture.repository("app", OWNER);

    let found = fixture.scan();
    assert_eq!(found.sizes("Node"), ["cache:Bun: 2"]);
    assert_eq!(found.sizes("app"), [""; 0]);

    let holders = |unit: usize| found.scan.units[unit].holders().collect::<Vec<_>>();
    let (node, app) = (holders(0), holders(1));
    let mib = |freed: Freed| freed.at_most / crate::fixture::MIB;
    assert_eq!((mib(found.scan.frees(&node)), mib(found.scan.frees(&app))), (0, 0));
    assert_eq!(mib(found.scan.frees(&[node, app].concat())), 2);
}
