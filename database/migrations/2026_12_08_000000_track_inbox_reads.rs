use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("users", |table| {
            table.big_integer("inbox_position").default(0);
        })
        .await?;

    tx.schema()
        .alter("audit_entries", |table| {
            table.big_integer("inbox_position").default(0);
            table.timestamp("read_at").nullable();
        })
        .await?;

    tx.query("UPDATE audit_entries SET inbox_position = id").statement().await?;
    tx.query(
        "UPDATE users SET inbox_position = COALESCE((SELECT MAX(inbox_position) FROM audit_entries WHERE audit_entries.user_id = users.id), 0)",
    )
    .statement()
    .await?;

    tx.schema()
        .alter("audit_entries", |table| {
            table.unique(["user_id", "inbox_position"]);
            table.index(["read_at"]);
        })
        .await
}
