//! Applications on macOS: the bundles in the Applications folders.

use std::{
    collections::HashSet,
    fs::Metadata,
    io::Cursor,
    path::{Path, PathBuf},
};

use plist::Value;
use reclaim_core::{Disk, Kind, Unit, Words, read_file, text};

use super::{Application, Evidence, NAME, Places, Role, drop_disputed, is_name, known, list, words};

/// Finds applications the way macOS keeps them.
pub struct OnMacos<'a> {
    /// Where the system starts, which is `/` outside of tests.
    pub root: &'a str,
}

/// Below the home folder.
const USERS_APPLICATIONS: &[&str] = &["Applications"];
const SYSTEMS_APPLICATIONS: &[&str] = &["Applications", "System/Applications"];
/// Where Apple documents that an application's folders go, by its identifier.
const PLACES: [(Role, &str); 3] =
    [(Role::Data, "Library/Application Support"), (Role::Data, "Library/Containers"), (Role::Cache, "Library/Caches")];

impl Kind for OnMacos<'_> {
    fn name(&self) -> &'static str {
        NAME
    }

    fn words(&self) -> Words {
        words()
    }

    /// They have no actions (46).
    fn can_be_cleared(&self) -> bool {
        false
    }

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let places = Places::new(disk);
        let (home, root) = (disk.home(), Path::new(self.root));
        // With their links, because a bundle behind one is only listed.
        let folders = USERS_APPLICATIONS.iter().map(|folder| home.join(folder));
        let folders = folders.chain(SYSTEMS_APPLICATIONS.iter().map(|folder| root.join(folder)));
        let mut bundles: Vec<_> = folders.flat_map(|folder| bundles_in(&folder)).collect();
        // One of them can be a link to another, and then it isn't a second application.
        bundles.sort_by_key(|bundle| !is_no_link(bundle));
        let mut seen = HashSet::new();
        bundles.retain(|bundle| bundle.canonicalize().is_ok_and(|bundle| seen.insert(bundle)));
        let mut applications: Vec<_> = bundles.into_iter().map(|bundle| application(bundle, &places)).collect();
        drop_disputed(&mut applications);
        applications.into_iter().map(Application::into_unit).collect()
    }
}

/// The bundles in a folder, and in the folders directly in it, such as Utilities.
fn bundles_in(folder: &Path) -> Vec<PathBuf> {
    let is_bundle = |path: &PathBuf| path.extension().is_some_and(|extension| extension == "app") && path.is_dir();
    let (mut bundles, others): (Vec<_>, Vec<_>) = list(folder).into_iter().partition(is_bundle);
    bundles.extend(others.iter().flat_map(|folder| list(folder)).filter(is_bundle));
    bundles
}

fn application(bundle: PathBuf, places: &Places) -> Application {
    let title = text(bundle.file_stem().map_or(&bundle, Path::new));
    let mut application = Application::new(text(&bundle), title, Some(bundle.clone()));
    if let Some(identifier) = identifier(&bundle) {
        if let Some(known) = known(&identifier) {
            application.add_known(known, places);
        }
        for (role, place) in PLACES {
            let folder = Path::new(place).join(&identifier);
            application.add(role, Evidence::Identifier, places.find(folder, Metadata::is_dir));
        }
        let settings = format!("Library/Preferences/{identifier}.plist");
        application.add(Role::Data, Evidence::Identifier, places.find(settings, Metadata::is_file));
    }
    let is_own = is_no_link(&bundle);
    application.add_program(bundle, is_own, places);
    application
}

/// Whether no link leads to the bundle, neither itself nor a folder around it.
fn is_no_link(bundle: &Path) -> bool {
    bundle.canonicalize().is_ok_and(|target| target == bundle)
}

/// The bundle identifier. One without a dot is only a name, and that is no evidence (74).
fn identifier(bundle: &Path) -> Option<String> {
    let information = Value::from_reader(Cursor::new(read_file(&bundle.join("Contents/Info.plist"))?)).ok()?;
    let identifier = information.as_dictionary()?.get("CFBundleIdentifier")?.as_string()?;
    (is_name(identifier) && identifier.contains('.')).then(|| identifier.to_owned())
}
