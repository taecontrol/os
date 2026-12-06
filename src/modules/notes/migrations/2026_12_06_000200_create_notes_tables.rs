use laravel::db::{AnyTransaction, col};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("notes", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("space_id");
            table.string("title").length(200);
            table.text("body");
            table.text("search_key");
            table.big_integer("version").default(1);
            table.foreign_id("created_by_connection_id").nullable();
            table.foreign_id("edited_by_connection_id").nullable();
            table.timestamp("created_at");
            table.timestamp("updated_at");

            table.unique(["user_id", "id"]);
            table.index(["user_id", "updated_at", "id"]);
            table.index(["user_id", "space_id", "updated_at", "id"]);
            table
                .foreign(["user_id", "space_id"])
                .references("spaces", ["user_id", "id"])
                .cascade_on_delete();
            table
                .foreign(["user_id", "created_by_connection_id"])
                .references("connections", ["user_id", "id"]);
            table
                .foreign(["user_id", "edited_by_connection_id"])
                .references("connections", ["user_id", "id"]);
            table.check("notes_version_check", col("version").ge(1));
        })
        .await?;

    tx.schema()
        .create("note_tags", |table| {
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("note_id");
            table.string("tag").length(32);

            table.primary(["user_id", "note_id", "tag"]);
            table.index(["user_id", "tag", "note_id"]);
            table
                .foreign(["user_id", "note_id"])
                .references("notes", ["user_id", "id"])
                .cascade_on_delete();
        })
        .await
}
