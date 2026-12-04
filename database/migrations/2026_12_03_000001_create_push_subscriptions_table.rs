use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("push_subscriptions", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("endpoint").length(1024).unique();
            table.string("p256dh").length(128);
            table.string("auth").length(64);
            table.timestamps();
        })
        .await
}
