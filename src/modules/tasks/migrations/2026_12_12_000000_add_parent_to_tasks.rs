use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("tasks", |table| {
            table.foreign_id("parent_id").nullable();

            table.index(["user_id", "parent_id"]);
            table
                .foreign(["user_id", "space_id", "parent_id"])
                .references("tasks", ["user_id", "space_id", "id"])
                .cascade_on_delete();
        })
        .await
}
