mod support;

use app::clients::Client;
use app::models::AuditEntry;
use laravel::db::{self, values};
use laravel::testing::prelude::*;
use serde_json::Value;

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
                inbox_position: app::inbox::next_position(alice.id).await?,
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
                inbox_position: app::inbox::next_position(alice.id).await?,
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
                inbox_position: app::inbox::next_position(bob.id).await?,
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
                inbox_position: app::inbox::next_position(owner.id).await?,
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
async fn home_previews_the_newest_entries_and_connection_access_carries_that_connections_own_entries(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("home-inbox@example.com").await?;
    let stranger = support::user("home-inbox-stranger@example.com").await?;
    let quiet = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let busy = support::connection(&owner, Client::Codex, 30).await?;
    let now = laravel::now().timestamp();

    for (index, connection_id) in [quiet.connection_id; 3]
        .into_iter()
        .chain([busy.connection_id; 3])
        .enumerate()
    {
        let at = now + std::time::Duration::from_secs(index as u64);
        let entry_id = db::table("audit_entries")
            .insert_get_id(
                values! {
                    user_id: owner.id,
                    inbox_position: app::inbox::next_position(owner.id).await?,
                    connection_id: connection_id,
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
    let home_messages: Vec<&Value> = home
        .prop("recentEntries")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| &entry["notification"]["message"])
        .collect();
    assert_eq!(home_messages, ["Alert 5", "Alert 4", "Alert 3"]);

    let connections = app.get("/connections").with_cookies_from(&signed_in).await;
    assert_eq!(connections.assert_inertia().prop("recentEntries"), None);

    let access = app
        .get(format!("/connections/{}/spaces", quiet.connection_id))
        .with_cookies_from(&signed_in)
        .await;
    access.assert_ok();
    assert_eq!(access.header("cache-control"), Some("private, no-store"));
    let access = access.json();
    let recent = access["recent"].as_array().unwrap();
    assert_eq!(
        recent
            .iter()
            .map(|entry| (&entry["connection"]["id"], &entry["notification"]["message"]))
            .collect::<Vec<_>>(),
        [
            (&json!(quiet.connection_id), &json!("Alert 2")),
            (&json!(quiet.connection_id), &json!("Alert 1")),
        ]
    );
    assert_eq!(access["capabilities"], json!([]));

    let stranger_in = support::sign_in(&app, &stranger.email, support::PASSWORD).await;
    app.get(format!("/connections/{}/spaces", quiet.connection_id))
        .with_cookies_from(&stranger_in)
        .await
        .assert_not_found();

    Ok(())
}
