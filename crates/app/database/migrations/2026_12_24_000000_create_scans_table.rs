use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("scans", |table| {
            table.id();
            // Both are bytes, because a path doesn't have to be text. The folder is empty for the whole disk.
            table.binary("folder");
            table.binary("home");
            // As JSON, because it is always read and replaced as a whole. What a new version
            // can't read counts as damaged, so a change to it needs a migration that removes the old ones.
            table.long_text("scan");
            table.unique(["folder", "home"]);
        })
        .await
}
