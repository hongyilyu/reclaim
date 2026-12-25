//! Tells the app how many migrations it has, which is the version of its database.

fn main() -> std::io::Result<()> {
    const MIGRATIONS: &str = "database/migrations";
    let files = std::fs::read_dir(MIGRATIONS)?.collect::<Result<Vec<_>, _>>()?;
    let count = files.iter().filter(|file| file.path().extension().is_some_and(|extension| extension == "rs")).count();
    println!("cargo::rerun-if-changed={MIGRATIONS}");
    println!("cargo::rustc-env=MIGRATIONS={count}");
    Ok(())
}
