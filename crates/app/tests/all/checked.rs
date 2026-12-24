//! No scan reaches a view that doesn't keep the limits, wherever it comes from.

use std::path::PathBuf;

use reclaim_app::Checked;
use reclaim_core::{BIGGEST, Scan};

use crate::fixture::scan;

#[test]
fn a_scan_that_keeps_every_limit_is_shown_as_it_is() {
    assert_eq!(*Checked::new(scan()).unwrap(), scan());
    let mut scan = scan();
    // One unit less, so that the numbers still fit together.
    scan.held.iter_mut().for_each(|held| held.bytes = 0);
    scan.held[0].bytes = BIGGEST;
    assert!(Checked::new(scan).is_ok());
}

/// Each of these would show a wrong unit or number, or stop the app.
#[test]
fn a_scan_that_breaks_a_limit_is_never_shown() {
    type Break = fn(&mut Scan);
    let breaks: [(&str, Break); 21] = [
        ("two units with the same key", |scan| {
            scan.units[1].unit.key = "Node".to_owned();
            scan.units[1].kind = scan.units[0].kind.clone();
        }),
        ("two parts with the same key", |scan| scan.units[1].unit.parts[0].key = "branch".to_owned()),
        ("a unit without a key", |scan| scan.units[0].unit.key.clear()),
        ("a kind without a name", |scan| scan.units[0].kind.clear()),
        ("a key with the character 0", |scan| scan.units[0].unit.key.push('\0')),
        ("a part with the character 0", |scan| scan.units[1].unit.parts[1].key.push('\0')),
        ("a folder with the character 0", |scan| scan.large_folders[0].key.push('\0')),
        ("a folder with the key of a file", |scan| scan.large_folders[0].key = "/home/ada/film-\\xFF".to_owned()),
        ("a file without a path", |scan| scan.large_files[0].path = PathBuf::new()),
        ("a part that isn't counted", |scan| scan.units[2].first = 3),
        ("a part after the last number", |scan| scan.units[2].first = usize::MAX),
        ("a folder with the number of a part", |scan| scan.large_folders[0].holder = 0),
        ("a file with a number that isn't there", |scan| scan.large_files[0].holder = 7),
        ("a unit inside that isn't there", |scan| scan.large_folders[0].units_inside.push(3)),
        ("a holder that isn't there", |scan| scan.held[7].holders = vec![7]),
        ("a holder twice", |scan| scan.held[2].holders = vec![2, 2]),
        ("holders out of order", |scan| scan.held[2].holders = vec![2, 0]),
        ("too many bytes in one place", |scan| scan.held[0].bytes = BIGGEST + 1),
        ("more bytes than a number can be", |scan| scan.held.iter_mut().for_each(|held| held.bytes = u64::MAX)),
        ("too big a disk", |scan| scan.space.size = BIGGEST + 1),
        ("too much that may be counted twice", |scan| scan.unasked.bytes = BIGGEST + 1),
    ];
    for (problem, break_it) in breaks {
        let mut scan = scan();
        break_it(&mut scan);
        assert!(Checked::new(scan).is_err(), "{problem}");
    }
}
