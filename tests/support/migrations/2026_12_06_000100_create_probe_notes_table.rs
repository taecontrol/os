use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("probe_notes", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("space_id");
            table.string("body").length(200);
            table.big_integer("agent_id").nullable();
            table.big_integer("version").default(1);
            table.boolean("swept").default(false);
            table.timestamps();

            table.index(["user_id", "space_id"]);
            table
                .foreign(["user_id", "space_id"])
                .references("spaces", ["user_id", "id"])
                .cascade_on_delete();
        })
        .await
}
