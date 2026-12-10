mod support;

use app::agents;
use app::capabilities::CapabilityKey;
use app::clients::Client;
use app::connections::Issued;
use app::grants::{self, Change, GrantScope};
use app::models::{GrantMode, Outcome, Reason, User};
use app::modules::tasks;
use app::modules::{self, Switch};
use app::names::Name;
use app::spaces::{self, Saved, SpaceId, SpaceName};
use laravel::db::{self, col};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Value, json};
use support::{call_tool, latest_entry, structured};

fn tasks_app() -> Application {
    app::testing::configure()
        .with_env("MODULES", "tasks")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .with_env("TASKS_CYCLE_TIMEZONE", "Europe/Madrid")
        .create()
}

async fn space(owner: &User, name: &str) -> laravel::Result<SpaceId> {
    let parsed = SpaceName::parse(name).expect("a valid Space name");
    match spaces::create(owner.id, &parsed).await? {
        Saved::Saved(space) => Ok(SpaceId::new(space.id)),
        Saved::Duplicate(_) | Saved::Missing => panic!("the Space {name} is new"),
    }
}

async fn reaching(owner: &User, reach: &[(SpaceId, &[CapabilityKey])]) -> laravel::Result<Issued> {
    let issued = support::connection(owner, Client::ClaudeAi, 30).await?;
    for (space, keys) in reach {
        for key in *keys {
            assert_eq!(
                grants::set(
                    owner.id,
                    issued.connection_id,
                    *key,
                    GrantScope::Space(*space),
                    GrantMode::Allow
                )
                .await?,
                Change::Applied
            );
        }
    }
    Ok(issued)
}

async fn named(owner: &User, name: &str) -> laravel::Result<()> {
    agents::create(owner.id, &Name::parse(name).expect("a valid name"), None).await?;
    Ok(())
}

async fn turn_on() -> laravel::Result<()> {
    modules::turn(tasks::KEY, Switch::On).await?;
    Ok(())
}

async fn call(app: &Application, issued: &Issued, tool: &str, arguments: Value) -> Value {
    let (status, response) = call_tool(app, &issued.token, tool, arguments).await;
    assert_eq!(status, StatusCode::OK, "{tool} answered {response}");
    response
}

async fn succeed(app: &Application, issued: &Issued, tool: &str, arguments: Value) -> Value {
    let response = call(app, issued, tool, arguments).await;
    assert_eq!(response["result"]["isError"], false, "{tool} failed: {response}");
    structured(&response).clone()
}

async fn refused(app: &Application, issued: &Issued, tool: &str, arguments: Value) -> Value {
    let response = call(app, issued, tool, arguments).await;
    assert_eq!(response["result"]["isError"], true, "{tool} should fail: {response}");
    structured(&response).clone()
}

fn both() -> &'static [CapabilityKey] {
    &[tasks::READ, tasks::WRITE]
}

async fn create(app: &Application, issued: &Issued, space: SpaceId, title: &str, owner: Value) -> (i64, i64) {
    let created = succeed(
        app,
        issued,
        "create_task",
        json!({
            "space": space.get(),
            "title": title,
            "outcome": format!("{title} is finished."),
            "owner_agent": owner,
            "agent": "Maxwell"
        }),
    )
    .await;
    (
        created["task"]["id"].as_i64().expect("an id"),
        created["task"]["version"].as_i64().expect("a version"),
    )
}

#[laravel::test(app = tasks_app)]
async fn an_agent_creates_a_task_with_an_owner_and_an_outcome_and_reads_it_back(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to("2026-12-10T10:00:00Z".parse::<Timestamp>()?);
    turn_on().await?;
    let owner = support::user("owner@example.test").await?;
    let content = space(&owner, "Content").await?;
    named(&owner, "Maxwell").await?;
    named(&owner, "Bass").await?;
    let issued = reaching(&owner, &[(content, both())]).await?;

    let created = succeed(
        &app,
        &issued,
        "create_task",
        json!({
            "space": content.get(),
            "title": "Publish the LinkedIn article",
            "outcome": "The article is live on LinkedIn and linked from the newsletter.",
            "owner_agent": "bass",
            "due_on": "2026-12-11",
            "links": [{ "kind": "pull_request", "url": "https://github.com/example/site/pull/212", "title": "PR #212 · Article" }],
            "agent": "Maxwell"
        }),
    )
    .await;
    let id = created["task"]["id"].as_i64().expect("an id");
    let entry = latest_entry(&owner).await?;
    assert_eq!(entry.tool.as_deref(), Some("create_task"));
    assert_eq!(entry.outcome, Some(Outcome::Succeeded));
    assert_eq!(entry.claimed_agent_name.as_deref(), Some("Maxwell"));

    let found = succeed(&app, &issued, "get_task", json!({ "id": id })).await;
    let task = &found["task"];
    assert_eq!(
        task["owner"],
        json!({ "kind": "agent", "name": "Bass", "deleted": false })
    );
    assert_eq!(task["status"], "to_do");
    assert_eq!(task["cycle"], "this");
    assert_eq!(task["cycle_starts_on"], "2026-12-07");
    assert_eq!(task["due_on"], "2026-12-11");
    assert_eq!(task["links"][0]["url"], "https://github.com/example/site/pull/212");
    assert_eq!(task["timeline"][0]["kind"], "created");
    assert_eq!(
        task["timeline"][0]["author"],
        json!({ "kind": "agent", "agent": "Maxwell", "agent_deleted": false, "connection": "Synthetic agent" })
    );
    assert_eq!(latest_entry(&owner).await?.tool.as_deref(), Some("create_task"));

    let board = succeed(&app, &issued, "list_tasks", json!({})).await;
    assert_eq!(board["this_cycle"][0]["id"], id);
    assert_eq!(board["cycle"]["starts_on"], "2026-12-07");
    Ok(())
}

#[laravel::test(app = tasks_app)]
async fn os_refuses_a_task_without_an_outcome_or_with_an_owner_it_does_not_know(
    app: Application,
) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("owner@example.test").await?;
    let content = space(&owner, "Content").await?;
    named(&owner, "Maxwell").await?;
    let issued = reaching(&owner, &[(content, both())]).await?;

    for outcome in [json!(null), json!("   ")] {
        let mut arguments = json!({ "space": content.get(), "title": "Untitled", "owner_agent": null });
        if !outcome.is_null() {
            arguments["outcome"] = outcome;
        }
        let refusal = refused(&app, &issued, "create_task", arguments).await;
        assert_eq!(refusal["outcome"], "invalid");
        assert_eq!(latest_entry(&owner).await?.reason, Some(Reason::InvalidInput));
    }
    let missing_owner = refused(
        &app,
        &issued,
        "create_task",
        json!({ "space": content.get(), "title": "Untitled", "outcome": "It is done." }),
    )
    .await;
    assert_eq!(missing_owner["outcome"], "invalid");

    let unknown = refused(
        &app,
        &issued,
        "create_task",
        json!({ "space": content.get(), "title": "Untitled", "outcome": "It is done.", "owner_agent": "Ghost" }),
    )
    .await;
    assert_eq!(unknown["reason"], "unknown_owner");
    assert_eq!(unknown["valid_names"], json!(["Maxwell"]));
    let refusal = latest_entry(&owner).await?;
    assert_eq!(refusal.outcome, Some(Outcome::Failed));
    assert_eq!(refusal.reason, Some(Reason::InvalidInput));
    assert_eq!(db::table("tasks").count().await?, 0);
    Ok(())
}

#[laravel::test(app = tasks_app)]
async fn a_connection_reaches_only_tasks_in_spaces_it_is_granted(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("owner@example.test").await?;
    let content = space(&owner, "Content").await?;
    let finance = space(&owner, "Finance").await?;
    named(&owner, "Maxwell").await?;
    let writer = reaching(&owner, &[(content, both()), (finance, both())]).await?;
    let reader = reaching(&owner, &[(content, &[tasks::READ])]).await?;
    let (hidden, version) = create(&app, &writer, finance, "Review the invoice", json!(null)).await;

    let board = succeed(&app, &reader, "list_tasks", json!({})).await;
    assert_eq!(board["this_cycle"], json!([]));
    let missing = refused(&app, &reader, "get_task", json!({ "id": hidden })).await;
    assert_eq!(missing["reason"], "not_found");
    let denied = refused(
        &app,
        &reader,
        "update_task",
        json!({ "space": content.get(), "id": hidden, "expected_version": version, "status": "done" }),
    )
    .await;
    assert_eq!(denied["outcome"], "refused");
    let elsewhere = refused(
        &app,
        &writer,
        "update_task",
        json!({ "space": content.get(), "id": hidden, "expected_version": version, "status": "done" }),
    )
    .await;
    assert_eq!(elsewhere["reason"], "not_found");

    let stranger = support::user("stranger@example.test").await?;
    let theirs = space(&stranger, "Content").await?;
    let stranger_agent = reaching(&stranger, &[(theirs, both())]).await?;
    let crossed = refused(&app, &stranger_agent, "get_task", json!({ "id": hidden })).await;
    assert_eq!(crossed["reason"], "not_found");
    Ok(())
}

#[laravel::test(app = tasks_app)]
async fn status_changes_land_in_the_timeline_and_closing_moves_a_task_to_history(
    app: Application,
) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("owner@example.test").await?;
    let content = space(&owner, "Content").await?;
    named(&owner, "Maxwell").await?;
    let issued = reaching(&owner, &[(content, both())]).await?;
    let (id, version) = create(&app, &issued, content, "Compare newsletter tools", json!("Maxwell")).await;

    let started = succeed(
        &app,
        &issued,
        "update_task",
        json!({ "space": content.get(), "id": id, "expected_version": version, "status": "in_progress" }),
    )
    .await;
    assert_eq!(started["task"]["version"], version + 1);
    let stale = refused(
        &app,
        &issued,
        "update_task",
        json!({ "space": content.get(), "id": id, "expected_version": version, "status": "done" }),
    )
    .await;
    assert_eq!(stale["reason"], "version_conflict");

    succeed(
        &app,
        &issued,
        "update_task",
        json!({ "space": content.get(), "id": id, "expected_version": version + 1, "status": "done" }),
    )
    .await;
    let after_close = refused(
        &app,
        &issued,
        "update_task",
        json!({ "space": content.get(), "id": id, "expected_version": version + 2, "title": "Renamed" }),
    )
    .await;
    assert_eq!(after_close["reason"], "task_closed");
    assert_eq!(latest_entry(&owner).await?.outcome, Some(Outcome::Failed));
    succeed(
        &app,
        &issued,
        "comment_on_task",
        json!({ "space": content.get(), "id": id, "body": "Picked the second one." }),
    )
    .await;

    let board = succeed(&app, &issued, "list_tasks", json!({})).await;
    assert_eq!(board["this_cycle"], json!([]));
    let history = succeed(&app, &issued, "search_task_history", json!({ "query": "newsletter" })).await;
    assert_eq!(history["tasks"][0]["id"], id);
    assert_eq!(history["tasks"][0]["status"], "done");
    let by_owner = succeed(&app, &issued, "search_task_history", json!({ "query": "maxwell" })).await;
    assert_eq!(by_owner["tasks"][0]["id"], id);
    let by_space = succeed(&app, &issued, "search_task_history", json!({ "query": "content" })).await;
    assert_eq!(by_space["tasks"][0]["id"], id);
    let nothing = succeed(&app, &issued, "search_task_history", json!({ "query": "invoice" })).await;
    assert_eq!(nothing["tasks"], json!([]));

    let full = succeed(&app, &issued, "get_task", json!({ "id": id })).await;
    let kinds: Vec<&str> = full["task"]["timeline"]
        .as_array()
        .expect("a timeline")
        .iter()
        .map(|entry| entry["kind"].as_str().expect("a kind"))
        .collect();
    assert_eq!(kinds, ["created", "status", "status", "comment"]);
    assert_eq!(full["task"]["timeline"][2]["to_status"], "done");
    Ok(())
}

#[laravel::test(app = tasks_app)]
async fn open_tasks_from_last_cycle_stay_until_moved_with_a_reason_or_dropped(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-12-10T10:00:00Z".parse::<Timestamp>()?);
    turn_on().await?;
    let owner = support::user("owner@example.test").await?;
    let content = space(&owner, "Content").await?;
    named(&owner, "Maxwell").await?;
    let issued = reaching(&owner, &[(content, both())]).await?;
    let (kept, kept_version) = create(&app, &issued, content, "Outline the idea", json!("Maxwell")).await;
    let (dropped, dropped_version) = create(&app, &issued, content, "Try a podcast", json!(null)).await;

    app.travel_to("2026-12-14T09:00:00Z".parse::<Timestamp>()?);
    let board = succeed(&app, &issued, "list_tasks", json!({})).await;
    assert_eq!(board["from_last_cycle"].as_array().map(Vec::len), Some(2));
    assert_eq!(board["cycle"]["starts_on"], "2026-12-14");

    let skipped = refused(
        &app,
        &issued,
        "update_task",
        json!({ "space": content.get(), "id": kept, "expected_version": kept_version, "status": "done" }),
    )
    .await;
    assert_eq!(skipped["reason"], "task_from_last_cycle");
    assert_eq!(latest_entry(&owner).await?.outcome, Some(Outcome::Failed));
    succeed(
        &app,
        &issued,
        "update_task",
        json!({ "space": content.get(), "id": kept, "expected_version": kept_version, "move_reason": "Waiting on the editor's notes." }),
    )
    .await;
    succeed(
        &app,
        &issued,
        "update_task",
        json!({ "space": content.get(), "id": dropped, "expected_version": dropped_version, "status": "dropped" }),
    )
    .await;

    let board = succeed(&app, &issued, "list_tasks", json!({})).await;
    assert_eq!(board["from_last_cycle"], json!([]));
    assert_eq!(board["this_cycle"][0]["id"], kept);
    let full = succeed(&app, &issued, "get_task", json!({ "id": kept })).await;
    let moved = &full["task"]["timeline"][1];
    assert_eq!(moved["kind"], "moved");
    assert_eq!(moved["body"], "Waiting on the editor's notes.");
    let again = refused(
        &app,
        &issued,
        "update_task",
        json!({ "space": content.get(), "id": kept, "expected_version": kept_version + 1, "move_reason": "Again." }),
    )
    .await;
    assert_eq!(again["reason"], "task_not_from_last_cycle");
    Ok(())
}

#[laravel::test(app = tasks_app)]
async fn the_owner_reads_tasks_in_os_even_while_the_module_is_off(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("owner@example.test").await?;
    let content = space(&owner, "Content").await?;
    named(&owner, "Maxwell").await?;
    let issued = reaching(&owner, &[(content, both())]).await?;
    let (id, _) = create(&app, &issued, content, "Write the checklist", json!("Maxwell")).await;
    succeed(
        &app,
        &issued,
        "create_task",
        json!({
            "space": content.get(),
            "title": "Plan the launch",
            "outcome": "The launch date is agreed.",
            "owner_agent": null,
            "cycle": "next"
        }),
    )
    .await;

    let home = app.get("/").acting_as(&owner).await;
    assert_eq!(
        home.assert_ok().assert_inertia().prop("tasks").cloned(),
        Some(json!({ "open": 1, "waiting": 0, "paused": false }))
    );

    let index = app.get("/tasks").acting_as(&owner).await;
    let page = index.assert_ok().assert_inertia();
    page.component("Tasks/Index");
    assert_eq!(
        page.prop("tasks").cloned().expect("tasks")[0]["title"],
        "Write the checklist"
    );
    assert_eq!(
        page.prop("tasks").cloned().expect("tasks")[0]["owner"]["name"],
        "Maxwell"
    );
    assert_eq!(page.prop("paused").cloned(), Some(json!(false)));
    let shown = app.get(format!("/tasks/{id}")).acting_as(&owner).await;
    let page = shown.assert_ok().assert_inertia();
    page.component("Tasks/Show");
    assert_eq!(
        page.prop("task").cloned().expect("task")["timeline"][0]["by"]["agent"],
        "Maxwell"
    );

    modules::turn(tasks::KEY, Switch::Off).await?;
    let paused = app.get(format!("/tasks/{id}")).acting_as(&owner).await;
    assert_eq!(
        paused.assert_ok().assert_inertia().prop("paused").cloned(),
        Some(json!(true))
    );
    let refusal = refused(&app, &issued, "list_tasks", json!({})).await;
    assert_eq!(refusal["reason"], "module_off");

    let stranger = support::user("stranger@example.test").await?;
    app.get(format!("/tasks/{id}"))
        .acting_as(&stranger)
        .await
        .assert_not_found();
    Ok(())
}

#[laravel::test(app = tasks_app)]
async fn deleting_a_space_deletes_its_tasks_and_their_timelines(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("owner@example.test").await?;
    let content = space(&owner, "Content").await?;
    named(&owner, "Maxwell").await?;
    let issued = reaching(&owner, &[(content, both())]).await?;
    create(&app, &issued, content, "Write the checklist", json!("Maxwell")).await;

    assert!(spaces::delete(owner.id, content.get()).await?);
    for table in ["tasks", "task_entries", "task_links"] {
        let left = db::table(table).filter(col("user_id").eq(owner.id)).count().await?;
        assert_eq!(left, 0, "{table} kept rows of a deleted Space");
    }
    Ok(())
}

#[laravel::test(app = tasks_app)]
async fn history_finds_accented_names_and_tells_a_retired_agent_from_its_namesake(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to("2026-12-06T23:00:00Z".parse::<Timestamp>()?);
    turn_on().await?;
    let owner = support::user("owner@example.test").await?;
    let design = space(&owner, "Diseño").await?;
    named(&owner, "José").await?;
    let issued = reaching(&owner, &[(design, both())]).await?;
    let created = succeed(
        &app,
        &issued,
        "create_task",
        json!({
            "space": design.get(),
            "title": "Publish the checklist",
            "outcome": "The checklist is live.",
            "owner_agent": "José",
            "agent": "José"
        }),
    )
    .await;
    let id = created["task"]["id"].as_i64().expect("an id");
    app.travel_to("2026-12-06T23:30:00Z".parse::<Timestamp>()?);
    succeed(
        &app,
        &issued,
        "update_task",
        json!({ "space": design.get(), "id": id, "expected_version": 1, "status": "done", "agent": "José" }),
    )
    .await;

    let retired: i64 = db::table("agents")
        .filter(col("user_id").eq(owner.id))
        .value("id")
        .await?
        .expect("José exists");
    assert!(agents::delete(owner.id, retired).await?);
    named(&owner, "José").await?;
    succeed(
        &app,
        &issued,
        "comment_on_task",
        json!({ "space": design.get(), "id": id, "body": "Shared it with the team.", "agent": "José" }),
    )
    .await;

    app.travel_to("2026-12-10T10:00:00Z".parse::<Timestamp>()?);
    for query in ["José", "Diseño", "diseno"] {
        let found = succeed(&app, &issued, "search_task_history", json!({ "query": query })).await;
        assert_eq!(found["tasks"][0]["id"], id, "searching {query}");
    }

    let full = succeed(&app, &issued, "get_task", json!({ "id": id })).await;
    let timeline = full["task"]["timeline"].as_array().expect("a timeline");
    assert_eq!(timeline[0]["author"]["agent"], "José");
    assert_eq!(timeline[0]["author"]["agent_deleted"], true);
    assert_eq!(timeline[2]["author"]["agent"], "José");
    assert_eq!(timeline[2]["author"]["agent_deleted"], false);

    let history = app.get("/tasks?view=history").acting_as(&owner).await;
    let listed = history
        .assert_ok()
        .assert_inertia()
        .prop("tasks")
        .cloned()
        .expect("tasks");
    assert_eq!(listed[0]["closedOn"], "2026-12-07");
    assert_eq!(
        listed[0]["closedIn"],
        json!({ "startsOn": "2026-12-07", "endsOn": "2026-12-13" })
    );
    Ok(())
}

fn live_events(page: &laravel::inertia::AssertablePage, prop: &str) -> Vec<String> {
    let page = serde_json::to_value(page.page()).expect("the page serializes");
    let mut events: Vec<String> = page["liveProps"][prop]["listeners"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .flat_map(|listener| listener["events"].as_array().cloned().unwrap_or_default())
        .filter_map(|event| event.as_str().map(str::to_owned))
        .collect();
    events.sort();
    events
}

#[laravel::test(app = tasks_app)]
async fn task_screens_follow_task_agent_and_space_changes(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("owner@example.test").await?;
    let content = space(&owner, "Content").await?;
    named(&owner, "Maxwell").await?;
    let issued = reaching(&owner, &[(content, both())]).await?;
    let (id, _) = create(&app, &issued, content, "Write the checklist", json!("Maxwell")).await;
    let following = ["AgentsUpdated", "SpacesUpdated", "TasksUpdated"];

    let history = app.get("/tasks?view=history").acting_as(&owner).await;
    let history = history.assert_ok().assert_inertia();
    assert_eq!(live_events(&history, "tasks"), following);
    assert_eq!(live_events(&history, "nextCursor"), following);
    let cycle = app.get("/tasks").acting_as(&owner).await;
    assert_eq!(live_events(&cycle.assert_ok().assert_inertia(), "tasks"), following);
    let detail = app.get(format!("/tasks/{id}")).acting_as(&owner).await;
    assert_eq!(live_events(&detail.assert_ok().assert_inertia(), "task"), following);
    Ok(())
}

async fn signed_in(app: &Application, owner: &User) -> TestResponse {
    support::sign_in(app, &owner.email, support::PASSWORD).await
}

fn field_error(response: &TestResponse, field: &str) -> String {
    response.json()["errors"][field][0]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_default()
}

async fn question_of(task: i64) -> laravel::Result<i64> {
    let row: Option<(i64,)> = db::table("task_entries")
        .filter(col("task_id").eq(task))
        .filter(col("to_status").eq("waiting_on_you"))
        .select(["id"])
        .order_by(col("id").desc())
        .first()
        .await?;
    Ok(row.expect("a question").0)
}

async fn owner_post(app: &Application, session: &TestResponse, path: String, body: Value) -> TestResponse {
    app.post(path).with_cookies_from(session).json(body).await
}

#[laravel::test(app = tasks_app)]
async fn an_agent_waits_on_the_owner_and_the_owner_answers_in_os(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-12-10T10:00:00Z".parse::<Timestamp>()?);
    turn_on().await?;
    let owner = support::user("owner@example.test").await?;
    let personal = space(&owner, "Personal").await?;
    named(&owner, "Sagan").await?;
    named(&owner, "Maxwell").await?;
    let issued = reaching(&owner, &[(personal, both())]).await?;
    let (id, version) = create(&app, &issued, personal, "Decide on the backup provider", json!("Sagan")).await;
    let ask = |status: &str, question: Option<&str>, version: i64| {
        let mut arguments = json!({ "space": personal.get(), "id": id, "expected_version": version, "status": status, "agent": "Sagan" });
        if let Some(question) = question {
            arguments["question"] = json!(question);
        }
        arguments
    };

    refused(&app, &issued, "update_task", ask("waiting_on_you", None, version)).await;
    refused(
        &app,
        &issued,
        "update_task",
        ask("in_progress", Some("Which one?"), version),
    )
    .await;
    let question = "Restic to B2 costs $4/month. Time Machine to the NAS stays at home. Which one?";
    let asked = succeed(
        &app,
        &issued,
        "update_task",
        ask("waiting_on_you", Some(question), version),
    )
    .await;
    assert_eq!(asked["task"]["status"], "waiting_on_you");
    assert!(
        ["not_configured", "no_phones"].contains(&asked["notified"].as_str().unwrap_or_default()),
        "{asked}"
    );
    let repeated = succeed(&app, &issued, "update_task", ask("waiting_on_you", Some(question), 2)).await;
    assert_eq!(repeated["task"]["version"], 2);
    assert!(repeated.get("notified").is_none_or(Value::is_null), "{repeated}");

    let home = app.get("/").acting_as(&owner).await;
    assert_eq!(
        home.assert_ok().assert_inertia().prop("tasks").cloned(),
        Some(json!({ "open": 1, "waiting": 1, "paused": false }))
    );
    let session = signed_in(&app, &owner).await;
    let index = app.get("/tasks").with_cookies_from(&session).await;
    let listed = index.assert_inertia().prop("tasks").cloned().expect("tasks");
    assert_eq!(listed[0]["question"]["body"], question);
    assert_eq!(listed[0]["question"]["by"]["agent"], "Sagan");
    let first = listed[0]["question"]["id"].as_i64().expect("question id");

    let follow_up = "Time Machine needs the NAS awake at night.\nIs that fine?";
    succeed(&app, &issued, "update_task", ask("waiting_on_you", Some(follow_up), 2)).await;
    let alerts: Vec<(String, Option<String>)> = db::table("notifications")
        .filter(col("user_id").eq(owner.id))
        .select(["message", "details"])
        .order_by(col("id").asc())
        .get()
        .await?;
    assert_eq!(
        alerts,
        vec![
            (question.to_owned(), Some(question.to_owned())),
            (
                "Time Machine needs the NAS awake at night.".to_owned(),
                Some(follow_up.to_owned())
            ),
        ]
    );
    let index = app.get("/tasks").with_cookies_from(&session).await;
    let listed = index.assert_inertia().prop("tasks").cloned().expect("tasks");
    let second = listed[0]["question"]["id"].as_i64().expect("question id");

    let stale = owner_post(
        &app,
        &session,
        format!("/tasks/{id}/answer"),
        json!({ "question": first, "body": "Restic." }),
    )
    .await;
    stale.assert_unprocessable();
    assert_eq!(
        field_error(&stale, "question"),
        "The question changed. Read the new one, then send your answer again."
    );
    let stranger = support::user("stranger@example.test").await?;
    let theirs = signed_in(&app, &stranger).await;
    owner_post(
        &app,
        &theirs,
        format!("/tasks/{id}/answer"),
        json!({ "question": second, "body": "Mine now." }),
    )
    .await
    .assert_not_found();
    owner_post(
        &app,
        &session,
        format!("/tasks/{id}/answer"),
        json!({ "question": second, "body": "Restic to B2. I want a copy outside the house." }),
    )
    .await
    .assert_redirect();
    owner_post(
        &app,
        &session,
        format!("/tasks/{id}/answer"),
        json!({ "question": second, "body": "Again." }),
    )
    .await
    .assert_unprocessable();

    let read = succeed(&app, &issued, "get_task", json!({ "id": id })).await;
    let timeline = read["task"]["timeline"].as_array().cloned().unwrap_or_default();
    assert_eq!(read["task"]["status"], "in_progress");
    assert_eq!(
        timeline[timeline.len() - 3..]
            .iter()
            .map(|entry| json!([
                entry["kind"],
                entry["author"]["kind"],
                entry["body"],
                entry["to_status"]
            ]))
            .collect::<Vec<_>>(),
        vec![
            json!(["status", "agent", follow_up, "waiting_on_you"]),
            json!([
                "comment",
                "user",
                "Restic to B2. I want a copy outside the house.",
                null
            ]),
            json!(["status", "user", null, "in_progress"]),
        ]
    );

    owner_post(
        &app,
        &session,
        format!("/tasks/{id}/status"),
        json!({ "expected_version": 4, "status": "in_progress" }),
    )
    .await
    .assert_unprocessable();
    owner_post(
        &app,
        &session,
        format!("/tasks/{id}/status"),
        json!({ "expected_version": 4, "status": "done" }),
    )
    .await
    .assert_redirect();
    owner_post(
        &app,
        &session,
        format!("/tasks/{id}/comments"),
        json!({ "body": "Thanks, Sagan." }),
    )
    .await
    .assert_redirect();
    let closed = succeed(&app, &issued, "get_task", json!({ "id": id })).await;
    assert_eq!(closed["task"]["status"], "done");
    assert_eq!(
        closed["task"]["timeline"]
            .as_array()
            .and_then(|t| t.last())
            .map(|e| e["body"].clone()),
        Some(json!("Thanks, Sagan."))
    );

    modules::turn(tasks::KEY, Switch::Off).await?;
    let paused = owner_post(
        &app,
        &session,
        format!("/tasks/{id}/comments"),
        json!({ "body": "While off." }),
    )
    .await;
    assert_eq!(paused.status(), StatusCode::CONFLICT);
    Ok(())
}

#[laravel::test(app = tasks_app)]
async fn the_owner_moves_or_drops_leftovers_and_answers_a_waiting_one_only_after_moving_it(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to("2026-12-10T10:00:00Z".parse::<Timestamp>()?);
    turn_on().await?;
    let owner = support::user("owner@example.test").await?;
    let content = space(&owner, "Content").await?;
    named(&owner, "Hubble").await?;
    named(&owner, "Maxwell").await?;
    let issued = reaching(&owner, &[(content, both())]).await?;
    let (kept, _) = create(
        &app,
        &issued,
        content,
        "Compare three newsletter tools",
        json!("Hubble"),
    )
    .await;
    let (dropped, _) = create(&app, &issued, content, "Try a podcast", json!(null)).await;
    let (waiting, version) = create(&app, &issued, content, "Pick the launch date", json!("Hubble")).await;
    succeed(
        &app,
        &issued,
        "update_task",
        json!({ "space": content.get(), "id": waiting, "expected_version": version, "status": "waiting_on_you", "question": "Friday or Monday?", "agent": "Hubble" }),
    )
    .await;

    app.travel_to("2026-12-14T09:00:00Z".parse::<Timestamp>()?);
    let asked = question_of(waiting).await?;
    let session = signed_in(&app, &owner).await;
    let home = app.get("/").with_cookies_from(&session).await;
    assert_eq!(
        home.assert_inertia().prop("tasks").cloned().expect("tasks")["waiting"],
        0
    );

    let done = owner_post(
        &app,
        &session,
        format!("/tasks/{kept}/status"),
        json!({ "expected_version": 1, "status": "done" }),
    )
    .await;
    done.assert_unprocessable();
    assert_eq!(
        field_error(&done, "task"),
        "This task is from last cycle. Move it into this cycle or drop it first."
    );
    owner_post(
        &app,
        &session,
        format!("/tasks/{kept}/move"),
        json!({ "expected_version": 1, "reason": "  " }),
    )
    .await
    .assert_unprocessable();
    owner_post(
        &app,
        &session,
        format!("/tasks/{kept}/move"),
        json!({ "expected_version": 1, "reason": "The vendor demo moved to Tuesday." }),
    )
    .await
    .assert_redirect();
    owner_post(
        &app,
        &session,
        format!("/tasks/{kept}/move"),
        json!({ "expected_version": 2, "reason": "Again." }),
    )
    .await
    .assert_unprocessable();
    owner_post(
        &app,
        &session,
        format!("/tasks/{dropped}/status"),
        json!({ "expected_version": 1, "status": "dropped" }),
    )
    .await
    .assert_redirect();

    owner_post(
        &app,
        &session,
        format!("/tasks/{waiting}/answer"),
        json!({ "question": asked, "body": "Friday." }),
    )
    .await
    .assert_unprocessable();
    owner_post(
        &app,
        &session,
        format!("/tasks/{waiting}/move"),
        json!({ "expected_version": 2, "reason": "Still deciding with the team." }),
    )
    .await
    .assert_redirect();
    owner_post(
        &app,
        &session,
        format!("/tasks/{waiting}/answer"),
        json!({ "question": asked, "body": "Friday." }),
    )
    .await
    .assert_redirect();

    let board = succeed(&app, &issued, "list_tasks", json!({})).await;
    assert_eq!(board["from_last_cycle"], json!([]));
    let moved = succeed(&app, &issued, "get_task", json!({ "id": kept })).await;
    let entry = moved["task"]["timeline"]
        .as_array()
        .and_then(|t| t.last())
        .cloned()
        .unwrap_or_default();
    assert_eq!(
        json!([entry["kind"], entry["author"]["kind"], entry["body"]]),
        json!(["moved", "user", "The vendor demo moved to Tuesday."])
    );
    let gone = succeed(&app, &issued, "get_task", json!({ "id": dropped })).await;
    assert_eq!(gone["task"]["status"], "dropped");
    let answered = succeed(&app, &issued, "get_task", json!({ "id": waiting })).await;
    assert_eq!(answered["task"]["status"], "in_progress");
    Ok(())
}

async fn subtask(app: &Application, issued: &Issued, space: SpaceId, parent: i64, title: &str, owner: Value) -> Value {
    call(
        app,
        issued,
        "create_task",
        json!({
            "space": space.get(),
            "parent": parent,
            "title": title,
            "outcome": format!("{title} is finished."),
            "owner_agent": owner,
            "agent": "Maxwell"
        }),
    )
    .await
}

#[laravel::test(app = tasks_app)]
async fn a_task_splits_into_subtasks_and_closes_only_after_each_one(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-12-10T10:00:00Z".parse::<Timestamp>()?);
    turn_on().await?;
    let owner = support::user("owner@example.test").await?;
    let personal = space(&owner, "Personal").await?;
    let content = space(&owner, "Content").await?;
    for name in ["Maxwell", "Builder", "Turing"] {
        named(&owner, name).await?;
    }
    let issued = reaching(&owner, &[(personal, both()), (content, both())]).await?;
    let (parent, _) = create(&app, &issued, personal, "Ship task owners in OS", json!("Builder")).await;
    let (elsewhere, _) = create(&app, &issued, content, "Plan the newsletter", json!(null)).await;

    let first = structured(
        &subtask(
            &app,
            &issued,
            personal,
            parent,
            "Add an owner to every task",
            json!("Builder"),
        )
        .await,
    )
    .clone();
    let first = first["task"]["id"].as_i64().expect("a subtask id");
    let second = structured(
        &subtask(
            &app,
            &issued,
            personal,
            parent,
            "Let agents reassign a task by name",
            json!("Turing"),
        )
        .await,
    )
    .clone();
    let second = second["task"]["id"].as_i64().expect("a subtask id");

    let deeper = subtask(&app, &issued, personal, first, "Too deep", json!(null)).await;
    assert_eq!(structured(&deeper)["reason"], "parent_is_subtask");
    assert_eq!(latest_entry(&owner).await?.outcome, Some(Outcome::Failed));
    let across = subtask(&app, &issued, personal, elsewhere, "Wrong Space", json!(null)).await;
    assert_eq!(structured(&across)["reason"], "parent_not_found");
    let missing = subtask(&app, &issued, personal, 9_999, "Nowhere", json!(null)).await;
    assert_eq!(structured(&missing)["reason"], "parent_not_found");
    refused(
        &app,
        &issued,
        "create_task",
        json!({ "space": personal.get(), "parent": parent, "cycle": "next", "title": "Later", "outcome": "Later is done.", "owner_agent": null }),
    )
    .await;

    let read = succeed(&app, &issued, "get_task", json!({ "id": parent })).await;
    assert_eq!(read["task"]["version"], 3);
    assert_eq!(
        read["task"]["subtask_progress"],
        json!({ "done": 0, "open": 2, "total": 2 })
    );
    assert_eq!(read["task"]["subtasks"].as_array().map(Vec::len), Some(2));
    let board = succeed(&app, &issued, "list_tasks", json!({})).await;
    let rows = board["this_cycle"].as_array().cloned().unwrap_or_default();
    let child = rows
        .iter()
        .find(|row| row["id"] == first)
        .expect("the subtask is listed");
    assert_eq!(child["parent_id"], parent);

    let blocked = refused(
        &app,
        &issued,
        "update_task",
        json!({
            "space": personal.get(), "id": parent, "expected_version": 3, "status": "done",
            "add_links": [{ "kind": "pull_request", "url": "https://github.com/example/app/pull/212", "title": "PR #212" }]
        }),
    )
    .await;
    assert_eq!(blocked["reason"], "subtasks_open");
    assert!(blocked.get("open").is_none());
    assert_eq!(latest_entry(&owner).await?.outcome, Some(Outcome::Failed));
    let unchanged = succeed(&app, &issued, "get_task", json!({ "id": parent })).await;
    assert_eq!(unchanged["task"]["version"], 3);
    assert_eq!(unchanged["task"]["links"], json!([]));
    let dropped = refused(
        &app,
        &issued,
        "update_task",
        json!({ "space": personal.get(), "id": parent, "expected_version": 3, "status": "dropped" }),
    )
    .await;
    assert_eq!(dropped["reason"], "subtasks_open");

    let session = signed_in(&app, &owner).await;
    owner_post(
        &app,
        &session,
        format!("/tasks/{first}/status"),
        json!({ "expected_version": 1, "status": "done" }),
    )
    .await
    .assert_redirect();
    let not_yet = owner_post(
        &app,
        &session,
        format!("/tasks/{parent}/status"),
        json!({ "expected_version": 3, "status": "done" }),
    )
    .await;
    not_yet.assert_unprocessable();
    assert_eq!(
        field_error(&not_yet, "subtasks"),
        "Not yet. Close its open subtasks first."
    );
    succeed(
        &app,
        &issued,
        "update_task",
        json!({ "space": personal.get(), "id": second, "expected_version": 1, "status": "dropped", "agent": "Turing" }),
    )
    .await;
    let shown = app.get(format!("/tasks/{parent}")).with_cookies_from(&session).await;
    let task = shown.assert_inertia().prop("task").cloned().expect("task");
    assert_eq!(task["progress"], json!({ "done": 1, "open": 0, "total": 2 }));
    assert_eq!(task["subtasks"][0]["status"], "done");
    owner_post(
        &app,
        &session,
        format!("/tasks/{parent}/status"),
        json!({ "expected_version": 3, "status": "done" }),
    )
    .await
    .assert_redirect();
    let late = subtask(&app, &issued, personal, parent, "After the fact", json!(null)).await;
    assert_eq!(structured(&late)["reason"], "parent_closed");

    let history = app.get("/tasks?view=history").with_cookies_from(&session).await;
    let page = history.assert_inertia();
    assert_eq!(page.prop("historyCount").cloned(), Some(json!(1)));
    assert_eq!(
        page.prop("tasks").cloned().expect("tasks").as_array().map(Vec::len),
        Some(1)
    );
    let searched = succeed(&app, &issued, "search_task_history", json!({})).await;
    assert_eq!(searched["tasks"].as_array().map(Vec::len), Some(3));
    Ok(())
}

#[laravel::test(app = tasks_app)]
async fn home_counts_a_planned_task_once_when_its_subtasks_wait_on_the_owner(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-12-10T10:00:00Z".parse::<Timestamp>()?);
    turn_on().await?;
    let owner = support::user("owner@example.test").await?;
    let personal = space(&owner, "Personal").await?;
    named(&owner, "Maxwell").await?;
    let issued = reaching(&owner, &[(personal, both())]).await?;
    let planned = succeed(
        &app,
        &issued,
        "create_task",
        json!({ "space": personal.get(), "title": "Plan the January issue", "outcome": "It has an outline.", "owner_agent": "Maxwell", "cycle": "next", "agent": "Maxwell" }),
    )
    .await;
    let parent = planned["task"]["id"].as_i64().expect("a task id");
    for title in ["Pick the lead story", "Pick the cover photo"] {
        let child = structured(&subtask(&app, &issued, personal, parent, title, json!("Maxwell")).await).clone();
        succeed(
            &app,
            &issued,
            "update_task",
            json!({ "space": personal.get(), "id": child["task"]["id"], "expected_version": 1, "status": "waiting_on_you", "question": format!("{title}: which one?"), "agent": "Maxwell" }),
        )
        .await;
    }
    let home = app.get("/").acting_as(&owner).await;
    assert_eq!(
        home.assert_ok().assert_inertia().prop("tasks").cloned(),
        Some(json!({ "open": 1, "waiting": 2, "paused": false }))
    );
    Ok(())
}

#[laravel::test(app = tasks_app)]
async fn subtasks_move_with_their_parent_and_wait_until_it_moves(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-12-10T10:00:00Z".parse::<Timestamp>()?);
    turn_on().await?;
    let owner = support::user("owner@example.test").await?;
    let personal = space(&owner, "Personal").await?;
    for name in ["Maxwell", "Sagan"] {
        named(&owner, name).await?;
    }
    let issued = reaching(&owner, &[(personal, both())]).await?;
    let (parent, _) = create(&app, &issued, personal, "Set up backups", json!("Sagan")).await;
    let child =
        structured(&subtask(&app, &issued, personal, parent, "Pick the provider", json!("Sagan")).await).clone();
    let child = child["task"]["id"].as_i64().expect("a subtask id");
    succeed(
        &app,
        &issued,
        "update_task",
        json!({ "space": personal.get(), "id": child, "expected_version": 1, "status": "waiting_on_you", "question": "B2 or the NAS?", "agent": "Sagan" }),
    )
    .await;

    app.travel_to("2026-12-14T09:00:00Z".parse::<Timestamp>()?);
    let session = signed_in(&app, &owner).await;
    let home = app.get("/").with_cookies_from(&session).await;
    assert_eq!(
        home.assert_inertia().prop("tasks").cloned().expect("tasks")["waiting"],
        0
    );
    let late = subtask(&app, &issued, personal, parent, "Test a restore", json!(null)).await;
    assert_eq!(structured(&late)["reason"], "parent_from_last_cycle");
    let alone = refused(
        &app,
        &issued,
        "update_task",
        json!({ "space": personal.get(), "id": child, "expected_version": 2, "move_reason": "Still deciding." }),
    )
    .await;
    assert_eq!(alone["reason"], "move_its_parent");
    owner_post(
        &app,
        &session,
        format!("/tasks/{child}/answer"),
        json!({ "question": question_of(child).await?, "body": "B2." }),
    )
    .await
    .assert_unprocessable();

    owner_post(
        &app,
        &session,
        format!("/tasks/{parent}/move"),
        json!({ "expected_version": 2, "reason": "The NAS arrives Tuesday." }),
    )
    .await
    .assert_redirect();
    let moved = succeed(&app, &issued, "get_task", json!({ "id": child })).await;
    assert_eq!(moved["task"]["cycle"], "this");
    assert_eq!(moved["task"]["version"], 3);
    assert_eq!(
        moved["task"]["timeline"]
            .as_array()
            .and_then(|t| t.last())
            .map(|e| json!([e["kind"], e["body"]])),
        Some(json!(["moved", "The NAS arrives Tuesday."]))
    );
    let home = app.get("/").with_cookies_from(&session).await;
    assert_eq!(
        home.assert_inertia().prop("tasks").cloned().expect("tasks"),
        json!({ "open": 1, "waiting": 1, "paused": false })
    );
    owner_post(
        &app,
        &session,
        format!("/tasks/{child}/answer"),
        json!({ "question": question_of(child).await?, "body": "B2." }),
    )
    .await
    .assert_redirect();
    Ok(())
}
