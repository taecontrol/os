use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("connections", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("client");
            table.string("name").length(64);
            table.timestamp("expires_at");
            table.timestamp("revoked_at").nullable();
            table.timestamps();

            table.unique(["user_id", "id"]);
        })
        .await?;

    tx.schema()
        .create("agent_tokens", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("connection_id");
            table.string("hash").length(64).unique();
            table.timestamps();

            table
                .foreign(["user_id", "connection_id"])
                .references("connections", ["user_id", "id"])
                .cascade_on_delete();
        })
        .await?;

    tx.schema()
        .create("authorization_codes", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("hash").length(64).unique();
            table.string("client");
            table.text("redirect_uri");
            table.string("code_challenge");
            table.string("connection_name").length(64);
            table.small_integer("lifetime_days");
            table.timestamp("expires_at");
            table.timestamp("redeemed_at").nullable();
            table.foreign_id("connection_id").nullable();
            table.timestamps();

            table
                .foreign(["user_id", "connection_id"])
                .references("connections", ["user_id", "id"])
                .cascade_on_delete();
        })
        .await
}
