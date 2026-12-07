use laravel::db::{AnyTransaction, col};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("note_embedding_profiles", |table| {
            table.char("id").length(64).primary();
            table.string("provider").length(64);
            table.string("model").length(200);
            table.integer("dimensions").nullable();
            table.integer("recipe_version");
            table.big_integer("last_attempted_note_id").default(0);
            table.big_integer("high_water_note_id").default(0);
            table.timestamp("retry_after").nullable();
            table.timestamp("created_at");
        })
        .await?;

    tx.schema()
        .create("note_embeddings", |table| {
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("note_id");
            table.char("profile_id").length(64);
            table.small_integer("chunks");
            table.binary("embedding");
            table.timestamp("updated_at");

            table.primary(["user_id", "note_id", "profile_id"]);
            table.index(["profile_id", "note_id"]);
            table
                .foreign(["user_id", "note_id"])
                .references("notes", ["user_id", "id"])
                .cascade_on_delete();
            table
                .foreign(["profile_id"])
                .references("note_embedding_profiles", ["id"])
                .cascade_on_delete();
            table.check("note_embeddings_chunks_check", col("chunks").ge(1));
        })
        .await
}
