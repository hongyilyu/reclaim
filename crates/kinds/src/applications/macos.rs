//! Applications on macOS: the bundles in the Applications folders.

use std::{
    collections::BTreeSet,
    fs::Metadata,
    io::Cursor,
    path::{Path, PathBuf},
};

use plist::Value;
use reclaim_core::{Disk, Kind, Unit, read_file, text};

use super::{Application, Evidence, NAME, Places, Role, drop_disputed, is_name, known, list};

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

    fn find(&self, disk: &Disk) -> Vec<Unit> {
        let places = Places::new(disk, self.root);
        let folders = places.folders(USERS_APPLICATIONS, SYSTEMS_APPLICATIONS);
        let bundles = folders.iter().flat_map(|folder| bundles_in(folder));
        // One of them can be a link to another.
        let bundles: BTreeSet<_> = bundles.filter_map(|bundle| places.resolve(&bundle)).collect();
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
    application.add(Role::Program, Evidence::Itself, Some(bundle));
    application
}

fn identifier(bundle: &Path) -> Option<String> {
    let information = Value::from_reader(Cursor::new(read_file(&bundle.join("Contents/Info.plist"))?)).ok()?;
    let identifier = information.as_dictionary()?.get("CFBundleIdentifier")?.as_string()?;
    is_name(identifier).then(|| identifier.to_owned())
}
