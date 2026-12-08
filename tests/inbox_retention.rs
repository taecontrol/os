mod support;

use app::clients::Client;
use app::config::inbox::Inbox;
use app::inbox;
use app::models::{AuditEntry, User};
use laravel::db::{self, values};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

async fn entry(
    owner: &User,
    connection_id: i64,
    outcome: Option<&str>,
    read_at: Option<Timestamp>,
) -> laravel::Result<i64> {
    let now = laravel::now().timestamp();
    let position = inbox::next_position(owner.id).await?;
    let id = db::table("audit_entries")
        .insert_get_id(
            values! {
                user_id: owner.id,
                connection_id: connection_id,
                capability: "notifications.send",
                outcome: outcome,
                started_at: now,
                finished_at: outcome.map(|_| now),
                inbox_position: position,
                read_at: read_at,
            },
            "id",
        )
        .await?;
    db::table("notifications")
        .insert(values! {
            user_id: owner.id,
            audit_entry_id: id,
            message: "Synthetic alert",
            created_at: now,
            updated_at: now,
        })
        .await?;
    Ok(id)
}

async fn exists(entry_id: i64) -> laravel::Result<bool> {
    AuditEntry::query().filter(AuditEntry::id.eq(entry_id)).exists().await
}

async fn has_notification(entry_id: i64) -> laravel::Result<bool> {
    db::table("notifications")
        .filter(db::col("audit_entry_id").eq(entry_id))
        .exists()
        .await
}

fn days_ago(days: i64, seconds: i64) -> Timestamp {
    laravel::now()
        .minus((days * 24).hours())
        .minus(seconds.seconds())
        .timestamp()
}

#[laravel::test(app = support::with_agents)]
async fn reaping_deletes_only_entries_read_longer_ago_than_the_retention(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let owner = support::user("retention@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let connection = issued.connection_id;

    let expired = entry(&owner, connection, Some("succeeded"), Some(days_ago(30, 1))).await?;
    let at_cutoff = entry(&owner, connection, Some("refused"), Some(days_ago(30, 0))).await?;
    let recent = entry(&owner, connection, Some("failed"), Some(days_ago(29, 0))).await?;
    let unread = entry(&owner, connection, Some("succeeded"), None).await?;
    let interrupted = entry(&owner, connection, None, Some(days_ago(31, 0))).await?;

    let deleted = inbox::reap(30).await?;

    assert_eq!(deleted, 3);
    assert!(!exists(expired).await?);
    assert!(!has_notification(expired).await?);
    assert!(!exists(at_cutoff).await?);
    assert!(!exists(interrupted).await?);
    assert!(exists(recent).await?);
    assert!(has_notification(recent).await?);
    assert!(exists(unread).await?);

    assert_eq!(inbox::reap(30).await?, 0);

    Ok(())
}

#[laravel::test(app = support::with_agents)]
async fn reaping_follows_the_configured_days_on_every_run(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let owner = support::user("configured@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let read_ten_days_ago = entry(&owner, issued.connection_id, Some("succeeded"), Some(days_ago(10, 0))).await?;

    assert_eq!(inbox::reap(30).await?, 0);
    assert!(exists(read_ten_days_ago).await?);
    assert_eq!(inbox::reap(7).await?, 1);
    assert!(!exists(read_ten_days_ago).await?);

    Ok(())
}

#[test]
fn retention_days_default_to_thirty_and_reject_anything_but_whole_days_in_range() {
    let configured = |raw: Option<&str>| {
        Inbox {
            retention_days: raw.map(str::to_owned),
        }
        .retention_days()
    };

    assert_eq!(configured(None), Ok(30));
    assert_eq!(configured(Some("7")), Ok(7));
    assert_eq!(configured(Some(" 90 ")), Ok(90));
    assert_eq!(configured(Some("3650")), Ok(3650));
    for invalid in ["", "0", "-1", "abc", "1.5", "3651", "99999999999"] {
        let problem = configured(Some(invalid)).expect_err(invalid);
        assert!(problem.contains("INBOX_RETENTION_DAYS"), "{problem}");
    }
}
