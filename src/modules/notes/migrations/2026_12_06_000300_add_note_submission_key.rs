use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("notes", |table| {
            table.string("submission_key").length(64).nullable();
            table.unique(["user_id", "submission_key"]);
        })
        .await
}
