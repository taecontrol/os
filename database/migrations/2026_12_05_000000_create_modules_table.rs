use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("modules", |table| {
            table.string("key").length(32).primary();
            table.boolean("enabled").default(false);
            table.timestamp("updated_at");
        })
        .await
}
