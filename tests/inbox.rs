mod support;

use app::clients::Client;
use app::models::AuditEntry;
use laravel::db::{self, values};
use laravel::testing::prelude::*;

#[laravel::test(app = support::with_agents)]
async fn inbox_lists_entries_newest_first_paginates_and_enforces_user_isolation(
    app: Application,
) -> laravel::Result<()> {
    let alice = support::user("inbox-alice@example.com").await?;
    let bob = support::user("inbox-bob@example.com").await?;
    let alice_conn = support::connection(&alice, Client::ClaudeAi, 30).await?;
    let bob_conn = support::connection(&bob, Client::Codex, 30).await?;
    let now = laravel::now().timestamp();

    let first_id = db::table("audit_entries")
        .insert_get_id(
            values! {
                user_id: alice.id,
                connection_id: alice_conn.connection_id,
                capability: "notifications.send",
                outcome: "succeeded",
                claimed_purpose: "First purpose",
                started_at: now,
                finished_at: now,
            },
            "id",
        )
        .await?;
    db::table("notifications")
        .insert(values! {
            user_id: alice.id,
            audit_entry_id: first_id,
            message: "First alert",
            details: "## Details\nSecret markdown only on show",
            created_at: now,
            updated_at: now,
        })
        .await?;

    let second_id = db::table("audit_entries")
        .insert_get_id(
            values! {
                user_id: alice.id,
                connection_id: alice_conn.connection_id,
                capability: "notifications.send",
                started_at: now,
            },
            "id",
        )
        .await?;
    db::table("notifications")
        .insert(values! {
            user_id: alice.id,
            audit_entry_id: second_id,
            message: "In flight alert",
            created_at: now,
            updated_at: now,
        })
        .await?;

    let bob_id = db::table("audit_entries")
        .insert_get_id(
            values! {
                user_id: bob.id,
                connection_id: bob_conn.connection_id,
                outcome: "refused",
                reason: "connection_revoked",
                started_at: now,
                finished_at: now,
            },
            "id",
        )
        .await?;

    let alice_signed_in = support::sign_in(&app, &alice.email, support::PASSWORD).await;
    let list_response = app.get("/inbox").with_cookies_from(&alice_signed_in).await;
    assert_eq!(list_response.header("cache-control"), Some("private, no-store"));
    let page = list_response.assert_inertia();
    page.component("Inbox");
    let data = page.prop("entries").unwrap()["data"].as_array().unwrap();
    assert_eq!(data.len(), 2);
    assert_eq!(data[0]["id"], second_id);
    assert_eq!(data[0]["status"], "in_progress");
    assert_eq!(data[1]["id"], first_id);
    assert_eq!(data[1]["notification"]["hasDetails"], true);
    assert!(data[1]["notification"].get("details").is_none());

    let detail_response = app
        .get(format!("/inbox/{first_id}"))
        .with_cookies_from(&alice_signed_in)
        .await;
    assert_eq!(detail_response.header("cache-control"), Some("private, no-store"));
    let detail_page = detail_response.assert_inertia();
    let selected = detail_page.prop("selectedEntry").unwrap();
    assert_eq!(selected["id"], first_id);
    assert_eq!(
        selected["notification"]["details"],
        "## Details\nSecret markdown only on show"
    );
    assert_eq!(selected["claims"]["purpose"], "First purpose");

    app.get(format!("/inbox/{bob_id}"))
        .with_cookies_from(&alice_signed_in)
        .await
        .assert_not_found();

    let paged = app
        .get(format!("/inbox?before={second_id}"))
        .with_cookies_from(&alice_signed_in)
        .await
        .assert_inertia();
    let older = paged.prop("entries").unwrap()["data"].as_array().unwrap();
    assert_eq!(older.len(), 1);
    assert_eq!(older[0]["id"], first_id);

    app.travel(130.seconds());
    let after_wait = app
        .get("/inbox")
        .with_cookies_from(&alice_signed_in)
        .await
        .assert_inertia();
    let after_data = after_wait.prop("entries").unwrap()["data"].as_array().unwrap();
    assert_eq!(after_data[0]["status"], "interrupted");

    let stored = AuditEntry::query()
        .filter(AuditEntry::id.eq(second_id))
        .first()
        .await?
        .unwrap();
    assert_eq!(stored.outcome, None);

    Ok(())
}

#[laravel::test(app = support::with_agents)]
async fn unauthenticated_inbox_deep_link_returns_to_the_entry_after_sign_in(app: Application) -> laravel::Result<()> {
    let owner = support::user("deeplink@example.com").await?;
    let conn = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let now = laravel::now().timestamp();

    let entry_id = db::table("audit_entries")
        .insert_get_id(
            values! {
                user_id: owner.id,
                connection_id: conn.connection_id,
                capability: "notifications.send",
                outcome: "succeeded",
                started_at: now,
                finished_at: now,
            },
            "id",
        )
        .await?;

    let target = format!("/inbox/{entry_id}");
    let redirected = app.get(&target).await;
    redirected.assert_redirect_to("/login");

    let signed_in = app
        .post("/login")
        .with_cookies_from(&redirected)
        .form([("email", owner.email.as_str()), ("password", support::PASSWORD)])
        .await;
    signed_in.assert_redirect_to(&target);

    Ok(())
}

#[laravel::test(app = support::with_agents)]
async fn home_and_connection_detail_pages_include_recent_inbox_entries_and_no_store_headers(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("home-inbox@example.com").await?;
    let conn = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let now = laravel::now().timestamp();

    for index in 0..4_u64 {
        let at = now + std::time::Duration::from_secs(index);
        let entry_id = db::table("audit_entries")
            .insert_get_id(
                values! {
                    user_id: owner.id,
                    connection_id: conn.connection_id,
                    capability: "notifications.send",
                    outcome: "succeeded",
                    started_at: at,
                    finished_at: at,
                },
                "id",
            )
            .await?;
        db::table("notifications")
            .insert(values! {
                user_id: owner.id,
                audit_entry_id: entry_id,
                message: format!("Alert {index}"),
                created_at: at,
                updated_at: at,
            })
            .await?;
    }

    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let home_response = app.get("/").with_cookies_from(&signed_in).await;
    assert_eq!(home_response.header("cache-control"), Some("private, no-store"));
    let home = home_response.assert_inertia();
    let home_entries = home.prop("recentEntries").unwrap().as_array().unwrap();
    assert_eq!(home_entries.len(), 3);
    assert_eq!(home_entries[0]["notification"]["message"], "Alert 3");
    assert_eq!(home_entries[2]["notification"]["message"], "Alert 1");

    let connection_response = app
        .get(format!("/connections/{}", conn.connection_id))
        .with_cookies_from(&signed_in)
        .await;
    assert_eq!(connection_response.header("cache-control"), Some("private, no-store"));
    let connection_page = connection_response.assert_inertia();
    connection_page.component("Connections");
    assert_eq!(
        connection_page.prop("selectedConnectionId"),
        Some(&json!(conn.connection_id))
    );
    assert_eq!(
        connection_page.prop("recentEntries").unwrap().as_array().unwrap().len(),
        3
    );

    Ok(())
}
