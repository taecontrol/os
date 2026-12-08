mod support;

use app::clients::Client;
use app::events::InboxUpdated;
use app::inbox;
use app::models::{AuditEntry, User};
use laravel::broadcast;
use laravel::db::{self, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

async fn insert_entry(owner: &User, connection_id: i64, position: i64) -> laravel::Result<i64> {
    let now = laravel::now().timestamp();
    db::table("audit_entries")
        .insert_get_id(
            values! {
                user_id: owner.id,
                connection_id: connection_id,
                capability: "notifications.send",
                outcome: "succeeded",
                started_at: now,
                finished_at: now,
                inbox_position: position,
            },
            "id",
        )
        .await
}

async fn entry(owner: &User, connection_id: i64) -> laravel::Result<i64> {
    let position = inbox::next_position(owner.id).await?;
    insert_entry(owner, connection_id, position).await
}

async fn stored(entry_id: i64) -> laravel::Result<AuditEntry> {
    Ok(AuditEntry::query()
        .filter(AuditEntry::id.eq(entry_id))
        .first()
        .await?
        .expect("the entry exists"))
}

async fn listed(app: &Application, session: &TestResponse) -> Value {
    app.get("/inbox")
        .with_cookies_from(session)
        .await
        .assert_inertia()
        .prop("entries")
        .unwrap()
        .clone()
}

#[laravel::test(app = support::with_agents)]
async fn viewing_or_prefetching_an_entry_never_marks_it_read(app: Application) -> laravel::Result<()> {
    let owner = support::user("reader@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let entry_id = entry(&owner, issued.connection_id).await?;
    let session = support::sign_in(&app, &owner.email, support::PASSWORD).await;

    app.get(format!("/inbox/{entry_id}"))
        .with_cookies_from(&session)
        .await
        .assert_inertia();
    app.get(format!("/inbox/{entry_id}"))
        .with_cookies_from(&session)
        .header("Purpose", "prefetch")
        .await
        .assert_inertia();

    assert_eq!(stored(entry_id).await?.read_at, None);
    let entries = listed(&app, &session).await;
    assert_eq!(entries["data"][0]["read"], false);
    assert_eq!(entries["hasUnread"], true);

    Ok(())
}

#[laravel::test(app = support::with_agents)]
async fn opening_an_entry_marks_it_read_once_and_only_for_its_owner(app: Application) -> laravel::Result<()> {
    let broadcasts = broadcast::fake();
    let owner = support::user("owner@example.com").await?;
    let stranger = support::user("stranger@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let entry_id = entry(&owner, issued.connection_id).await?;
    let session = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let stranger_session = support::sign_in(&app, &stranger.email, support::PASSWORD).await;

    app.post(format!("/inbox/{entry_id}/read"))
        .json(json!({}))
        .await
        .assert_unauthorized();
    app.post(format!("/inbox/{entry_id}/read"))
        .with_cookies_from(&stranger_session)
        .json(json!({}))
        .await
        .assert_not_found();
    assert_eq!(stored(entry_id).await?.read_at, None);
    assert!(broadcasts.broadcasted::<InboxUpdated>().is_empty());

    app.post(format!("/inbox/{entry_id}/read"))
        .with_cookies_from(&session)
        .json(json!({}))
        .await
        .assert_no_content();
    let first_read = stored(entry_id).await?.read_at.expect("the entry is read");
    assert_eq!(broadcasts.broadcasted::<InboxUpdated>().len(), 1);

    app.travel(5.days());
    app.post(format!("/inbox/{entry_id}/read"))
        .with_cookies_from(&session)
        .json(json!({}))
        .await
        .assert_no_content();
    assert_eq!(stored(entry_id).await?.read_at, Some(first_read));
    assert_eq!(broadcasts.broadcasted::<InboxUpdated>().len(), 1);

    let entries = listed(&app, &session).await;
    assert_eq!(entries["data"][0]["read"], true);
    assert_eq!(entries["hasUnread"], false);

    Ok(())
}

#[laravel::test(app = support::with_agents)]
async fn marking_all_read_covers_older_entries_but_not_a_later_commit_with_a_lower_id(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("bulk@example.com").await?;
    let other = support::user("other@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let other_issued = support::connection(&other, Client::Codex, 30).await?;
    let oldest = entry(&owner, issued.connection_id).await?;
    let shown = entry(&owner, issued.connection_id).await?;
    let others = entry(&other, other_issued.connection_id).await?;
    let session = support::sign_in(&app, &owner.email, support::PASSWORD).await;

    let entries = listed(&app, &session).await;
    let through = entries["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["position"].as_i64().unwrap())
        .max()
        .unwrap();

    let late_position = inbox::next_position(owner.id).await?;
    let late_with_lower_id = insert_entry(&owner, issued.connection_id, late_position).await?;
    let later_position = inbox::next_position(owner.id).await?;
    let later = insert_entry(&owner, issued.connection_id, later_position).await?;
    db::table("audit_entries")
        .filter(db::col("id").eq(late_with_lower_id))
        .update(values! { id: oldest - 1_000_000 })
        .await?;
    let late_with_lower_id = oldest - 1_000_000;

    app.post("/inbox/read")
        .with_cookies_from(&session)
        .json(json!({ "through": "soon" }))
        .await
        .assert_unprocessable();
    app.post("/inbox/read")
        .with_cookies_from(&session)
        .json(json!({ "through": later_position + 1 }))
        .await
        .assert_unprocessable();
    assert_eq!(stored(later).await?.read_at, None);
    app.post("/inbox/read")
        .with_cookies_from(&session)
        .json(json!({ "through": through }))
        .await
        .assert_no_content();

    assert!(stored(oldest).await?.read_at.is_some());
    assert!(stored(shown).await?.read_at.is_some());
    assert_eq!(stored(late_with_lower_id).await?.read_at, None);
    assert_eq!(stored(later).await?.read_at, None);
    assert_eq!(stored(others).await?.read_at, None);

    Ok(())
}

#[laravel::test(app = support::with_agents)]
async fn every_attempt_takes_the_next_inbox_position_of_its_owner(app: Application) -> laravel::Result<()> {
    let owner = support::user("positions@example.com").await?;
    let session = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let token = support::connect(&app, &session).await;

    support::call_tool(&app, &token, "send_notification", json!({ "message": "First" })).await;
    let first = support::latest_entry(&owner).await?;
    support::call_tool(&app, &token, "send_notification", json!({ "message": "Second" })).await;
    let second = support::latest_entry(&owner).await?;

    assert_eq!(second.inbox_position, first.inbox_position + 1);
    assert_eq!(first.read_at, None);

    Ok(())
}
