use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("modules", |table| {
            table.string("key").length(32).primary();
            table.boolean("enabled").default(false);
            table.timestamp("updated_at");
        })
        .await
}
