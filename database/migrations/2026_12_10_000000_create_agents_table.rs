use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("agents", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("name").length(64);
            table.string("name_key").length(192);
            table.foreign_id("created_by_connection_id").nullable();
            table.timestamp("deleted_at").nullable();
            table.timestamps();

            table.unique(["user_id", "id"]);
            table.index(["user_id", "name_key"]);
            table
                .foreign(["user_id", "created_by_connection_id"])
                .references("connections", ["user_id", "id"]);
        })
        .await?;

    tx.query("CREATE UNIQUE INDEX agents_live_name_unique ON agents (user_id, name_key) WHERE deleted_at IS NULL")
        .statement()
        .await?;

    tx.schema()
        .alter("audit_entries", |table| {
            table.big_integer("claimed_agent_id").nullable();
            table.string("claimed_agent_name").length(64).nullable();
        })
        .await
}
