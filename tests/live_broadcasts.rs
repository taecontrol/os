mod support;

use app::clients::Client;
use app::connections;
use app::events::{AgentsUpdated, ConnectionsUpdated, InboxUpdated, NotesUpdated, SpacesUpdated};
use app::grants::{self, GrantScope};
use app::models::{GrantMode, User};
use app::modules::{self, Switch, notes};
use app::notifications;
use laravel::broadcast::{self, Broadcasted};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::json;

const SECRET_MESSAGE: &str = "Pick up the passport at 5pm, door code 4417";

fn live_app() -> Application {
    app::testing::configure()
        .with_env("MODULES", "notes")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .create()
}

fn reverb_app() -> Application {
    app::testing::configure()
        .with_env("BROADCAST_CONNECTION", "reverb")
        .with_env("REVERB_APP_ID", "os-test")
        .with_env("REVERB_APP_KEY", "os-test-key")
        .with_env("REVERB_APP_SECRET", "os-test-secret")
        .with_env("REVERB_HOST", "127.0.0.1")
        .with_env("REVERB_PORT", "1")
        .with_env("REVERB_SCHEME", "http")
        .create()
}

async fn signed_in(app: &Application, user: &User) -> TestResponse {
    support::sign_in(app, &user.email, support::PASSWORD).await
}

async fn subscribe(app: &Application, session: Option<&TestResponse>, channel: &str) -> TestResponse {
    let request = app
        .post("/broadcasting/auth")
        .form([("socket_id", "1234.5678"), ("channel_name", channel)]);
    match session {
        Some(session) => request.with_cookies_from(session).await,
        None => request.await,
    }
}

fn only_on_channel_of(records: &[Broadcasted], user: &User) {
    let channel = format!("private-users.{}", user.id);
    assert!(!records.is_empty(), "expected at least one broadcast");
    for record in records {
        assert_eq!(
            record.channels,
            std::slice::from_ref(&channel),
            "{} went to the wrong channel",
            record.name
        );
        assert_eq!(record.payload, json!({}), "{} carried data in its payload", record.name);
    }
}

fn live_listeners(page: &laravel::inertia::AssertablePage, prop: &str) -> Vec<(String, String, String)> {
    let page = serde_json::to_value(page.page()).expect("the page serializes");
    let Some(listeners) = page["liveProps"][prop]["listeners"].as_array() else {
        panic!("{prop} is not live: {}", page["liveProps"]);
    };
    let mut found: Vec<(String, String, String)> = listeners
        .iter()
        .flat_map(|listener| {
            let name = listener["channel"]["name"].as_str().unwrap_or_default().to_owned();
            let kind = listener["channel"]["type"].as_str().unwrap_or_default().to_owned();
            listener["events"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(move |event| {
                    (
                        name.clone(),
                        kind.clone(),
                        event.as_str().unwrap_or_default().to_owned(),
                    )
                })
        })
        .collect();
    found.sort();
    found
}

fn expect_live(page: &laravel::inertia::AssertablePage, user: &User, prop: &str, events: &[&str]) {
    let channel = format!("users.{}", user.id);
    let mut expected: Vec<(String, String, String)> = events
        .iter()
        .map(|event| (channel.clone(), "private".to_owned(), (*event).to_owned()))
        .collect();
    expected.sort();
    assert_eq!(live_listeners(page, prop), expected, "listeners of {prop}");
}

fn live_props(page: &laravel::inertia::AssertablePage) -> Vec<String> {
    let page = serde_json::to_value(page.page()).expect("the page serializes");
    let mut props: Vec<String> = page["liveProps"]
        .as_object()
        .map(|props| props.keys().cloned().collect())
        .unwrap_or_default();
    props.sort();
    props
}

#[laravel::test(app = reverb_app)]
async fn only_the_owner_may_subscribe_to_their_channel(app: Application) -> laravel::Result<()> {
    let owner = support::user("owner@example.com").await?;
    let stranger = support::user("stranger@example.com").await?;
    let owner_session = signed_in(&app, &owner).await;
    let stranger_session = signed_in(&app, &stranger).await;
    let channel = format!("private-users.{}", owner.id);

    let granted = subscribe(&app, Some(&owner_session), &channel).await;
    granted.assert_ok();
    let auth = granted.json()["auth"].as_str().unwrap_or_default().to_owned();
    assert!(auth.starts_with("os-test-key:"), "unexpected grant: {auth}");

    subscribe(&app, Some(&stranger_session), &channel)
        .await
        .assert_status(StatusCode::FORBIDDEN);
    subscribe(&app, None, &channel)
        .await
        .assert_status(StatusCode::FORBIDDEN);
    subscribe(&app, Some(&owner_session), &format!("users.{}", owner.id))
        .await
        .assert_status(StatusCode::FORBIDDEN);
    subscribe(&app, Some(&owner_session), "private-users.me")
        .await
        .assert_status(StatusCode::FORBIDDEN);
    subscribe(&app, Some(&owner_session), &format!("presence-users.{}", owner.id))
        .await
        .assert_status(StatusCode::FORBIDDEN);

    Ok(())
}

#[laravel::test(app = live_app)]
async fn writes_announce_themselves_only_to_their_owner_with_empty_payloads(app: Application) -> laravel::Result<()> {
    let broadcasts = broadcast::fake();
    modules::turn(notes::KEY, Switch::On).await?;
    let owner = support::user("owner@example.com").await?;
    let bystander = support::user("bystander@example.com").await?;
    let session = signed_in(&app, &owner).await;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;

    app.post("/spaces")
        .with_cookies_from(&session)
        .header("X-Socket-ID", "111.222")
        .form([("name", "Family")])
        .await
        .assert_redirect();
    let spaces = broadcasts.broadcasted::<SpacesUpdated>();
    only_on_channel_of(&spaces, &owner);
    assert_eq!(spaces[0].socket.as_deref(), Some("111.222"));
    let family = app::spaces::list(owner.id).await?;
    let family = family.first().expect("the Space was created").id;

    grants::set(
        owner.id,
        issued.connection_id,
        notifications::SEND,
        GrantScope::Installation,
        GrantMode::Allow,
    )
    .await?;
    only_on_channel_of(&broadcasts.broadcasted::<ConnectionsUpdated>(), &owner);

    let (status, _) = support::call_tool(
        &app,
        &issued.token,
        "send_notification",
        json!({ "title": "Reminder", "message": SECRET_MESSAGE }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    only_on_channel_of(&broadcasts.broadcasted::<InboxUpdated>(), &owner);

    app.post("/notes")
        .with_cookies_from(&session)
        .json(json!({ "space": family, "title": "Passport", "body": SECRET_MESSAGE }))
        .await
        .assert_redirect();
    only_on_channel_of(&broadcasts.broadcasted::<NotesUpdated>(), &owner);

    app.post("/agents")
        .with_cookies_from(&session)
        .form([("name", "Scout")])
        .await
        .assert_redirect();
    only_on_channel_of(&broadcasts.broadcasted::<AgentsUpdated>(), &owner);

    let before = broadcasts.broadcasted::<ConnectionsUpdated>().len();
    assert!(connections::revoke(owner.id, issued.connection_id).await?);
    assert_eq!(broadcasts.broadcasted::<ConnectionsUpdated>().len(), before + 1);

    let everything = [
        broadcasts.broadcasted::<InboxUpdated>(),
        broadcasts.broadcasted::<ConnectionsUpdated>(),
        broadcasts.broadcasted::<SpacesUpdated>(),
        broadcasts.broadcasted::<NotesUpdated>(),
        broadcasts.broadcasted::<AgentsUpdated>(),
    ]
    .concat();
    only_on_channel_of(&everything, &owner);
    let bystander_channel = format!("private-users.{}", bystander.id);
    assert!(
        everything
            .iter()
            .all(|record| !record.channels.contains(&bystander_channel))
    );
    let wire = serde_json::to_string(&everything.iter().map(|record| &record.payload).collect::<Vec<_>>())?;
    assert!(!wire.contains("passport") && !wire.contains("4417"));

    Ok(())
}

#[laravel::test(app = live_app)]
async fn refused_and_unchanged_writes_stay_quiet(app: Application) -> laravel::Result<()> {
    let broadcasts = broadcast::fake();
    let owner = support::user("owner@example.com").await?;
    let session = signed_in(&app, &owner).await;

    app.post("/spaces")
        .with_cookies_from(&session)
        .form([("name", "")])
        .await
        .assert_redirect();
    app.delete("/spaces/999999")
        .with_cookies_from(&session)
        .await
        .assert_not_found();
    assert!(!connections::revoke(owner.id, 999_999).await?);

    broadcasts.assert_nothing_broadcasted();

    Ok(())
}

#[laravel::test(app = live_app)]
async fn screens_mark_their_changing_props_live_on_the_owners_channel(app: Application) -> laravel::Result<()> {
    modules::turn(notes::KEY, Switch::On).await?;
    let owner = support::user("owner@example.com").await?;
    let session = signed_in(&app, &owner).await;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let (inbox, connections, spaces, notes) = ("InboxUpdated", "ConnectionsUpdated", "SpacesUpdated", "NotesUpdated");

    let home = app.get("/").with_cookies_from(&session).await.assert_inertia();
    home.component("Home");
    expect_live(&home, &owner, "recentEntries", &[inbox, "AgentsUpdated"]);
    expect_live(&home, &owner, "connections", &[connections]);
    expect_live(&home, &owner, "spaces", &[spaces]);
    expect_live(&home, &owner, "notes", &[notes]);
    expect_live(&home, &owner, "agents", &["AgentsUpdated"]);
    expect_live(&home, &owner, "checkedAt", &[inbox, connections, spaces, notes]);
    let reloaded = home.reload_only(&["recentEntries", "checkedAt"]).await;
    reloaded
        .has("recentEntries")
        .has("checkedAt")
        .missing("connections")
        .missing("spaces");
    assert_eq!(live_props(&reloaded), ["checkedAt", "recentEntries"]);

    let listing = app.get("/inbox").with_cookies_from(&session).await.assert_inertia();
    listing.component("Inbox");
    expect_live(&listing, &owner, "entries", &[inbox, "AgentsUpdated"]);
    expect_live(&listing, &owner, "connections", &[connections]);
    expect_live(&listing, &owner, "checkedAt", &[inbox, connections]);
    let reloaded = listing.reload_only(&["entries", "checkedAt"]).await;
    reloaded.has("entries").missing("connections");
    assert_eq!(live_props(&reloaded), ["checkedAt", "entries"]);

    support::call_tool(&app, &issued.token, "list_agents", json!({})).await;
    let refused = support::latest_entry(&owner).await?;
    let opened = app
        .get(format!("/inbox/{}", refused.id))
        .with_cookies_from(&session)
        .await
        .assert_inertia();
    expect_live(&opened, &owner, "selectedEntry", &["AgentsUpdated"]);

    let screen = app
        .get("/connections")
        .with_cookies_from(&session)
        .await
        .assert_inertia();
    screen.component("Connections").has_count("connections", 1);
    expect_live(&screen, &owner, "connections", &[connections]);
    expect_live(&screen, &owner, "checkedAt", &[connections]);
    let detail = app
        .get(format!("/connections/{}", issued.connection_id))
        .with_cookies_from(&session)
        .await
        .assert_inertia();
    expect_live(&detail, &owner, "connections", &[connections]);
    assert!(connections::revoke(owner.id, issued.connection_id).await?);
    let refreshed = screen.reload_only(&["connections", "checkedAt"]).await;
    refreshed.equals("connections.0.liveness", "revoked");

    let listed = app.get("/spaces").with_cookies_from(&session).await.assert_inertia();
    listed.component("Spaces");
    expect_live(&listed, &owner, "spaces", &[spaces]);
    expect_live(&listed, &owner, "grants", &[connections, spaces]);
    expect_live(&listed, &owner, "connections", &[connections]);
    expect_live(&listed, &owner, "checkedAt", &[connections, spaces]);
    assert!(!live_props(&listed).contains(&"capabilities".to_owned()));
    app.post("/spaces")
        .with_cookies_from(&session)
        .form([("name", "Garden")])
        .await
        .assert_redirect();
    listed
        .reload_only(&["spaces", "checkedAt"])
        .await
        .has_count("spaces", 1)
        .missing("grants");

    let notes_page = app.get("/notes").with_cookies_from(&session).await.assert_inertia();
    notes_page.component("Notes/Index");
    expect_live(&notes_page, &owner, "notes", &[notes, spaces]);
    expect_live(&notes_page, &owner, "total", &[notes]);
    expect_live(&notes_page, &owner, "tags", &[notes]);
    expect_live(&notes_page, &owner, "spaces", &[spaces]);
    expect_live(&notes_page, &owner, "checkedAt", &[notes, spaces]);
    notes_page
        .reload_only(&["notes", "total", "checkedAt"])
        .await
        .has("notes")
        .equals("total", 0)
        .missing("spaces");

    let agents_page = app.get("/agents").with_cookies_from(&session).await.assert_inertia();
    agents_page.component("Agents");
    expect_live(&agents_page, &owner, "agents", &["AgentsUpdated"]);
    assert_eq!(live_props(&agents_page), ["agents"]);

    Ok(())
}
