use laravel::db::{AnyTransaction, col};

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("grants", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("connection_id");
            table.string("capability").length(64);
            table.string("mode").length(8);
            table.timestamps();

            table.unique(["user_id", "connection_id", "capability"]);
            table
                .foreign(["user_id", "connection_id"])
                .references("connections", ["user_id", "id"])
                .cascade_on_delete();
            table.check("grants_mode_check", col("mode").is_in(["allow", "ask", "deny"]));
        })
        .await?;

    tx.schema()
        .create("audit_entries", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("connection_id");
            table.string("capability").length(64).nullable();
            table.string("outcome").length(16).nullable();
            table.string("reason").length(32).nullable();
            table.string("claimed_purpose").length(200).nullable();
            table.string("claimed_session").length(128).nullable();
            table.timestamp("started_at");
            table.timestamp("finished_at").nullable();

            table.unique(["user_id", "id"]);
            table.index(["user_id", "connection_id", "id"]);
            table
                .foreign(["user_id", "connection_id"])
                .references("connections", ["user_id", "id"])
                .cascade_on_delete();
            table.check(
                "audit_entries_outcome_check",
                col("outcome").is_null() | col("outcome").is_in(["succeeded", "failed", "refused"]),
            );
            table.check(
                "audit_entries_finished_check",
                (col("outcome").is_null() & col("finished_at").is_null())
                    | (col("outcome").is_not_null() & col("finished_at").is_not_null()),
            );
        })
        .await?;

    tx.schema()
        .create("notifications", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("audit_entry_id");
            table.string("message").length(200);
            table.text("details").nullable();
            table.timestamps();

            table.unique(["user_id", "audit_entry_id"]);
            table
                .foreign(["user_id", "audit_entry_id"])
                .references("audit_entries", ["user_id", "id"])
                .cascade_on_delete();
        })
        .await?;

    tx.schema()
        .alter("push_subscriptions", |table| {
            table.big_integer("revision").default(1);
            table.check("push_subscriptions_revision_check", col("revision").gt(0));
            table.index(["user_id", "id"]);
        })
        .await
}
