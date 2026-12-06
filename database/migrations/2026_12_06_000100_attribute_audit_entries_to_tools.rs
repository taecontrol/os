use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("audit_entries", |table| {
            table.string("tool").length(64).nullable();
        })
        .await
}
