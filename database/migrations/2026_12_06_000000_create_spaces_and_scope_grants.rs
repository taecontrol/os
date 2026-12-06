use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("spaces", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("name").length(64);
            table.string("name_key").length(192);
            table.timestamps();

            table.unique(["user_id", "id"]);
            table.unique(["user_id", "name_key"]);
        })
        .await?;

    tx.schema()
        .alter("grants", |table| {
            table.drop_unique(["user_id", "connection_id", "capability"]);
            table.foreign_id("space_id").nullable();

            table.unique(["user_id", "connection_id", "capability", "space_id"]);
            table.index(["user_id", "space_id"]);
            table
                .foreign(["user_id", "space_id"])
                .references("spaces", ["user_id", "id"])
                .cascade_on_delete();
        })
        .await?;

    tx.query(
        "CREATE UNIQUE INDEX grants_installation_unique ON grants (user_id, connection_id, capability) WHERE space_id IS NULL",
    )
    .statement()
    .await?;

    tx.schema()
        .alter("audit_entries", |table| {
            table.big_integer("space_id").nullable();
            table.string("space_name").length(64).nullable();

            table.index(["user_id", "space_id", "id"]);
        })
        .await
}
