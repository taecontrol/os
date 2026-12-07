use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("private_storage_claims", |table| {
            table.char("id").length(36).primary();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.timestamp("expires_at").nullable();

            table.unique(["user_id", "id"]);
            table.index(["expires_at", "id"]);
        })
        .await?;

    tx.schema()
        .create("transfer_tickets", |table| {
            table.char("token_hash").length(64).primary();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("connection_id");
            table.string("module_key").length(32);
            table.string("tool_name").length(64);
            table.foreign_id("space_id");
            table.text("payload_json");
            table.timestamp("expires_at");
            table.timestamp("created_at");

            table
                .foreign(["user_id", "connection_id"])
                .references("connections", ["user_id", "id"])
                .cascade_on_delete();
            table
                .foreign(["user_id", "space_id"])
                .references("spaces", ["user_id", "id"])
                .cascade_on_delete();
            table.index(["expires_at"]);
        })
        .await
}
