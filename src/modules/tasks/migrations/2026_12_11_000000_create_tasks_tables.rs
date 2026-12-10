use laravel::db::{Transaction, col};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("tasks", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("space_id");
            table.string("title").length(200);
            table.string("outcome").length(300);
            table.text("search_key");
            table.foreign_id("owner_agent_id").nullable();
            table.string("status").length(16);
            table.date("cycle_starts_on");
            table.date("due_on").nullable();
            table.timestamp("closed_at").nullable();
            table.big_integer("version").default(1);
            table.foreign_id("created_by_connection_id").nullable();
            table.timestamp("created_at");
            table.timestamp("updated_at");

            table.unique(["user_id", "id"]);
            table.unique(["user_id", "space_id", "id"]);
            table.index(["user_id", "closed_at", "cycle_starts_on"]);
            table.index(["user_id", "space_id", "closed_at", "cycle_starts_on"]);
            table
                .foreign(["user_id", "space_id"])
                .references("spaces", ["user_id", "id"])
                .cascade_on_delete();
            table
                .foreign(["user_id", "owner_agent_id"])
                .references("agents", ["user_id", "id"]);
            table
                .foreign(["user_id", "created_by_connection_id"])
                .references("connections", ["user_id", "id"]);
            table.check(
                "tasks_status_check",
                col("status").is_in(["to_do", "in_progress", "waiting_on_you", "done", "dropped"]),
            );
            table.check(
                "tasks_closed_check",
                (col("status").is_in(["done", "dropped"]) & col("closed_at").is_not_null())
                    | (col("status").is_in(["to_do", "in_progress", "waiting_on_you"]) & col("closed_at").is_null()),
            );
            table.check("tasks_version_check", col("version").ge(1));
        })
        .await?;

    tx.schema()
        .create("task_links", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("task_id");
            table.string("kind").length(16);
            table.string("url").length(2048);
            table.string("title").length(200);
            table.timestamp("created_at");

            table.unique(["user_id", "task_id", "url"]);
            table
                .foreign(["user_id", "task_id"])
                .references("tasks", ["user_id", "id"])
                .cascade_on_delete();
            table.check(
                "task_links_kind_check",
                col("kind").is_in(["pull_request", "issue", "ticket", "thread", "other"]),
            );
        })
        .await?;

    tx.schema()
        .create("task_entries", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("task_id");
            table.string("kind").length(16);
            table.text("body").nullable();
            table.string("from_status").length(16).nullable();
            table.string("to_status").length(16).nullable();
            table.foreign_id("author_agent_id").nullable();
            table.foreign_id("author_connection_id").nullable();
            table.timestamp("created_at");

            table.index(["user_id", "task_id", "id"]);
            table
                .foreign(["user_id", "task_id"])
                .references("tasks", ["user_id", "id"])
                .cascade_on_delete();
            table
                .foreign(["user_id", "author_agent_id"])
                .references("agents", ["user_id", "id"]);
            table
                .foreign(["user_id", "author_connection_id"])
                .references("connections", ["user_id", "id"]);
            table.check(
                "task_entries_kind_check",
                col("kind").is_in(["created", "comment", "status", "moved", "edited", "linked"]),
            );
        })
        .await
}
