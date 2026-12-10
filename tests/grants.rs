mod support;

use app::clients::Client;
use app::models::{AuditEntry, Grant, Notification, User};
use laravel::db::{self, values};
use laravel::testing::prelude::*;

#[laravel::test(app = support::with_agents)]
async fn a_user_can_allow_and_remove_notification_grants_on_active_and_blocked_connections(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("grants-owner@example.com").await?;
    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let active = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let blocked = support::connection(&owner, Client::ClaudeCode, 30).await?;
    let revoked = support::connection(&owner, Client::Codex, 30).await?;
    app::connections::revoke(owner.id, revoked.connection_id).await?;

    let initial = support::listed(&app, &signed_in).await;
    assert_eq!(initial.len(), 3);
    assert!(initial.iter().all(|row| row["notificationsAllowed"] == false));

    let url = format!("/connections/{}/grants/notifications.send", active.connection_id);
    app.put(&url)
        .with_cookies_from(&signed_in)
        .json(json!({ "mode": "allow" }))
        .await
        .assert_redirect();
    app.put(&url)
        .with_cookies_from(&signed_in)
        .json(json!({ "mode": "allow" }))
        .await
        .assert_redirect();

    let count = Grant::query()
        .filter(Grant::user_id.eq(owner.id) & Grant::connection_id.eq(active.connection_id))
        .count()
        .await?;
    assert_eq!(count, 1);

    app.put(format!(
        "/connections/{}/grants/notifications.send",
        blocked.connection_id
    ))
    .with_cookies_from(&signed_in)
    .json(json!({ "mode": "allow" }))
    .await
    .assert_redirect();

    let ask_resp = app
        .put(&url)
        .with_cookies_from(&signed_in)
        .json(json!({ "mode": "ask" }))
        .await;
    ask_resp.assert_unprocessable();
    assert!(ask_resp.json()["errors"]["mode"].is_array());

    let deny_resp = app
        .put(&url)
        .with_cookies_from(&signed_in)
        .json(json!({ "mode": "deny" }))
        .await;
    deny_resp.assert_unprocessable();
    assert!(deny_resp.json()["errors"]["mode"].is_array());

    let revoked_resp = app
        .put(format!(
            "/connections/{}/grants/notifications.send",
            revoked.connection_id
        ))
        .with_cookies_from(&signed_in)
        .json(json!({ "mode": "allow" }))
        .await;
    revoked_resp.assert_unprocessable();
    assert!(revoked_resp.json()["errors"]["mode"].is_array());

    app.put(format!("/connections/{}/grants/unknown.cap", active.connection_id))
        .with_cookies_from(&signed_in)
        .json(json!({ "mode": "allow" }))
        .await
        .assert_not_found();

    app.delete(&url).with_cookies_from(&signed_in).await.assert_redirect();
    app.delete(&url).with_cookies_from(&signed_in).await.assert_redirect();

    let remaining = Grant::query()
        .filter(Grant::user_id.eq(owner.id) & Grant::connection_id.eq(active.connection_id))
        .count()
        .await?;
    assert_eq!(remaining, 0);

    Ok(())
}

#[laravel::test(app = support::with_agents)]
async fn grants_and_audit_tables_enforce_user_isolation_and_cascade_on_delete(app: Application) -> laravel::Result<()> {
    let alice = support::user("alice-grants@example.com").await?;
    let bob = support::user("bob-grants@example.com").await?;
    let alice_conn = support::connection(&alice, Client::ClaudeAi, 30).await?;
    let bob_signed_in = support::sign_in(&app, &bob.email, support::PASSWORD).await;

    app.put(format!(
        "/connections/{}/grants/notifications.send",
        alice_conn.connection_id
    ))
    .with_cookies_from(&bob_signed_in)
    .json(json!({ "mode": "allow" }))
    .await
    .assert_not_found();

    app.delete(format!(
        "/connections/{}/grants/notifications.send",
        alice_conn.connection_id
    ))
    .with_cookies_from(&bob_signed_in)
    .await
    .assert_not_found();

    app.get(format!("/connections/{}", alice_conn.connection_id))
        .with_cookies_from(&bob_signed_in)
        .await
        .assert_not_found();

    let now = laravel::now().timestamp();
    let cross_grant = db::table("grants")
        .insert(values! {
            user_id: bob.id,
            connection_id: alice_conn.connection_id,
            capability: "notifications.send",
            mode: "allow",
            created_at: now,
            updated_at: now,
        })
        .await;
    assert!(cross_grant.is_err());

    let cross_audit = db::table("audit_entries")
        .insert(values! {
            user_id: bob.id,
            inbox_position: app::inbox::next_position(bob.id).await?,
            connection_id: alice_conn.connection_id,
            started_at: now,
        })
        .await;
    assert!(cross_audit.is_err());

    let alice_signed_in = support::sign_in(&app, &alice.email, support::PASSWORD).await;
    app.put(format!(
        "/connections/{}/grants/notifications.send",
        alice_conn.connection_id
    ))
    .with_cookies_from(&alice_signed_in)
    .json(json!({ "mode": "allow" }))
    .await
    .assert_redirect();

    let entry_id = db::table("audit_entries")
        .insert_get_id(
            values! {
                user_id: alice.id,
                inbox_position: app::inbox::next_position(alice.id).await?,
                connection_id: alice_conn.connection_id,
                capability: "notifications.send",
                outcome: "refused",
                reason: "not_granted",
                started_at: now,
                finished_at: now,
            },
            "id",
        )
        .await?;

    let cross_notification = db::table("notifications")
        .insert(values! {
            user_id: bob.id,
            audit_entry_id: entry_id,
            message: "Cross user",
            created_at: now,
            updated_at: now,
        })
        .await;
    assert!(cross_notification.is_err());

    db::table("notifications")
        .insert(values! {
            user_id: alice.id,
            audit_entry_id: entry_id,
            message: "Owned by Alice",
            created_at: now,
            updated_at: now,
        })
        .await?;

    User::query().filter(User::id.eq(alice.id)).delete().await?;

    assert_eq!(Grant::query().filter(Grant::user_id.eq(alice.id)).count().await?, 0);
    assert_eq!(
        AuditEntry::query()
            .filter(AuditEntry::user_id.eq(alice.id))
            .count()
            .await?,
        0
    );
    assert_eq!(
        Notification::query()
            .filter(Notification::user_id.eq(alice.id))
            .count()
            .await?,
        0
    );

    Ok(())
}
