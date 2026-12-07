use laravel::db::{AnyTransaction, Driver, col};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("note_attachments", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("note_id");
            table.char("claim_id").length(36);
            table.string("filename").length(255);
            table.string("media_type").length(255);
            table.big_integer("size_bytes");
            table.char("sha256").length(64);
            table.char("submission_hash").length(64).nullable();
            table.foreign_id("created_by_connection_id").nullable();
            table.timestamp("created_at");

            table.unique(["claim_id"]);
            table.unique(["user_id", "note_id", "submission_hash"]);
            table.index(["user_id", "note_id", "created_at", "id"]);
            table
                .foreign(["user_id", "note_id"])
                .references("notes", ["user_id", "id"])
                .cascade_on_delete();
            table
                .foreign(["user_id", "claim_id"])
                .references("private_storage_claims", ["user_id", "id"])
                .cascade_on_delete();
            table
                .foreign(["user_id", "created_by_connection_id"])
                .references("connections", ["user_id", "id"]);
            table.check("note_attachments_size_check", col("size_bytes").ge(0));
        })
        .await?;

    match tx.driver() {
        Driver::Sqlite => {
            tx.query(
                "CREATE TRIGGER note_attachments_delete_claim AFTER DELETE ON note_attachments \
                 BEGIN DELETE FROM private_storage_claims WHERE user_id = OLD.user_id AND id = OLD.claim_id; END",
            )
            .statement()
            .await?;
        }
        Driver::Postgres => {
            tx.query(
                "CREATE FUNCTION note_attachments_delete_claim_fn() RETURNS TRIGGER AS $$ \
                 BEGIN DELETE FROM private_storage_claims WHERE user_id = OLD.user_id AND id = OLD.claim_id; RETURN OLD; END; \
                 $$ LANGUAGE plpgsql",
            )
            .statement()
            .await?;
            tx.query(
                "CREATE TRIGGER note_attachments_delete_claim AFTER DELETE ON note_attachments \
                 FOR EACH ROW EXECUTE FUNCTION note_attachments_delete_claim_fn()",
            )
            .statement()
            .await?;
        }
        _ => {}
    }

    Ok(())
}
