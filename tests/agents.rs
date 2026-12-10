mod support;

use app::agents::{self, Saved};
use app::capabilities::Capability;
use app::clients::Client;
use app::connections::Issued;
use app::gate::{Admission, Attempt, Claims, EntryId, Finished};
use app::grants::{self, GrantScope};
use app::mcp::{self, ToolCall};
use app::models::{Agent, AuditEntry, GrantMode, Outcome, Reason, User};
use app::modules::{self, Module, Switch};
use app::names::Name;
use app::notifications;
use app::spaces::{self, SpaceId, SpaceName};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use rmcp::model::{CallToolResult, JsonObject, Tool};
use serde_json::Value;
use support::probe::{self, ProbeNote};
use support::{latest_entry, structured};

fn capped() -> Application {
    app::testing::configure()
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .with_env("AGENTS_MAX_PER_USER", "2")
        .create()
}

async fn agent(owner: &User, name: &str) -> laravel::Result<Agent> {
    let name = Name::parse(name).expect("the test names a valid agent");
    match agents::create(owner.id, &name, None).await? {
        Saved::Saved(agent) => Ok(agent),
        other => panic!("creating {name:?} gave {other:?}", name = name.as_str()),
    }
}

async fn space(owner: &User, name: &str) -> laravel::Result<SpaceId> {
    let name = SpaceName::parse(name).expect("the test names a valid Space");
    match spaces::create(owner.id, &name).await? {
        spaces::Saved::Saved(space) => Ok(SpaceId::new(space.id)),
        _ => panic!("the Space was not created"),
    }
}

async fn allow(owner: &User, issued: &Issued, capability: app::capabilities::CapabilityKey, scope: GrantScope) {
    grants::set(owner.id, issued.connection_id, capability, scope, GrantMode::Allow)
        .await
        .expect("the grant is saved");
}

async fn call(app: &Application, issued: &Issued, tool: &str, arguments: Value) -> Value {
    let (status, response) = support::call_tool(app, &issued.token, tool, arguments).await;
    assert_eq!(status, StatusCode::OK);
    response
}

fn text(response: &Value) -> String {
    response["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

async fn entry_count(owner: &User) -> laravel::Result<u64> {
    AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .count()
        .await
}

async fn shown_agent(app: &Application, signed_in: &TestResponse, entry: i64) -> Value {
    let page = app
        .get(format!("/inbox/{entry}"))
        .with_cookies_from(signed_in)
        .await
        .assert_inertia();
    page.prop("selectedEntry").cloned().unwrap_or_default()["agent"].clone()
}

fn errors(response: &TestResponse) -> Vec<String> {
    response.json()["errors"]["name"]
        .as_array()
        .map(|messages| {
            messages
                .iter()
                .filter_map(|message| message.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

#[laravel::test(app = support::with_probe)]
async fn a_signed_call_reaches_the_module_and_the_inbox_shows_the_agent(app: Application) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("signer@example.com").await?;
    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let work = space(&owner, "Work").await?;
    allow(&owner, &issued, probe::WRITE, GrantScope::Space(work)).await;
    let scout = agent(&owner, "Scout").await?;

    let (_, listed) = support::rpc(
        &app,
        &issued.token,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await;
    let tools = listed["result"]["tools"].as_array().cloned().unwrap_or_default();
    assert!(!tools.is_empty());
    for tool in &tools {
        let argument = &tool["inputSchema"]["properties"]["agent"];
        assert_eq!(argument["type"], "string", "{} lacks the agent argument", tool["name"]);
        assert_eq!(argument["maxLength"], 64);
        let required = tool["inputSchema"]["required"].as_array().cloned().unwrap_or_default();
        assert!(
            !required.contains(&json!("agent")),
            "{} requires a signature",
            tool["name"]
        );
    }

    let written = call(
        &app,
        &issued,
        probe::TOOL,
        json!({ "space": work.get(), "body": "Signed", "agent": "  SCOUT " }),
    )
    .await;
    assert_eq!(structured(&written)["outcome"], "written");
    let note = ProbeNote::query()
        .filter(ProbeNote::user_id.eq(owner.id))
        .first()
        .await?
        .expect("the note was written");
    assert_eq!(note.agent_id, Some(scout.id));
    let signed = latest_entry(&owner).await?;
    assert_eq!(signed.outcome, Some(Outcome::Succeeded));
    assert_eq!(signed.claimed_agent_id, Some(scout.id));
    assert_eq!(signed.claimed_agent_name.as_deref(), Some("SCOUT"));
    assert_eq!(
        shown_agent(&app, &signed_in, signed.id).await,
        json!({ "name": "Scout", "standing": "known" })
    );

    call(
        &app,
        &issued,
        probe::TOOL,
        json!({ "space": work.get(), "body": "Unsigned" }),
    )
    .await;
    let unsigned = latest_entry(&owner).await?;
    assert_eq!(unsigned.claimed_agent_id, None);
    assert_eq!(unsigned.claimed_agent_name, None);
    assert_eq!(shown_agent(&app, &signed_in, unsigned.id).await, Value::Null);

    app.put(format!("/agents/{}", scout.id))
        .with_cookies_from(&signed_in)
        .json(json!({ "name": "Scout Prime" }))
        .await
        .assert_redirect();
    assert_eq!(
        shown_agent(&app, &signed_in, signed.id).await,
        json!({ "name": "Scout Prime", "standing": "known" })
    );

    let typo = call(
        &app,
        &issued,
        probe::TOOL,
        json!({ "space": work.get(), "body": "Typo", "agent": "Scuot" }),
    )
    .await;
    assert_eq!(typo["result"]["isError"], true);
    assert_eq!(
        structured(&typo),
        &json!({
            "outcome": "refused",
            "reason": "unknown_agent",
            "field": "agent",
            "valid_names": ["Scout Prime"],
        })
    );
    assert!(text(&typo).contains("Scout Prime"), "{}", text(&typo));
    let refused = latest_entry(&owner).await?;
    assert_eq!(refused.outcome, Some(Outcome::Refused));
    assert_eq!(refused.reason, Some(Reason::UnknownAgent));
    assert_eq!(refused.claimed_agent_id, None);
    assert_eq!(refused.claimed_agent_name.as_deref(), Some("Scuot"));
    assert_eq!(
        shown_agent(&app, &signed_in, refused.id).await,
        json!({ "name": "Scuot", "standing": "unknown" })
    );

    app.delete(format!("/agents/{}", scout.id))
        .with_cookies_from(&signed_in)
        .await
        .assert_redirect_to("/agents");
    assert_eq!(
        shown_agent(&app, &signed_in, signed.id).await,
        json!({ "name": "Scout Prime", "standing": "deleted" })
    );
    let after_delete = call(
        &app,
        &issued,
        probe::TOOL,
        json!({ "space": work.get(), "body": "Ghost", "agent": "Scout Prime" }),
    )
    .await;
    assert_eq!(structured(&after_delete)["reason"], "unknown_agent");
    assert_eq!(structured(&after_delete)["valid_names"], json!([]));

    let malformed = call(
        &app,
        &issued,
        probe::TOOL,
        json!({ "space": work.get(), "body": "Number", "agent": 42 }),
    )
    .await;
    assert_eq!(structured(&malformed)["reason"], "invalid_input");
    assert_eq!(latest_entry(&owner).await?.reason, Some(Reason::InvalidInput));
    assert_eq!(
        ProbeNote::query()
            .filter(ProbeNote::user_id.eq(owner.id))
            .count()
            .await?,
        2
    );

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn a_connection_that_cannot_run_the_tool_never_learns_agent_names(app: Application) -> laravel::Result<()> {
    let owner = support::user("precedence@example.com").await?;
    let granted = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let stranger = support::connection(&owner, Client::Codex, 30).await?;
    let work = space(&owner, "Work").await?;
    allow(&owner, &granted, probe::WRITE, GrantScope::Space(work)).await;
    agent(&owner, "Scout").await?;

    let ungranted = call(
        &app,
        &stranger,
        probe::TOOL,
        json!({ "space": work.get(), "body": "x", "agent": "Nobody" }),
    )
    .await;
    assert_eq!(
        structured(&ungranted),
        &json!({ "outcome": "refused", "reason": "not_granted" })
    );
    assert!(!text(&ungranted).contains("Scout"));
    let entry = latest_entry(&owner).await?;
    assert_eq!(entry.reason, Some(Reason::NotGranted));
    assert_eq!(entry.claimed_agent_name, None);

    let off = call(
        &app,
        &granted,
        probe::TOOL,
        json!({ "space": work.get(), "body": "x", "agent": "Nobody" }),
    )
    .await;
    assert_eq!(
        structured(&off),
        &json!({ "outcome": "refused", "reason": "module_off" })
    );
    assert!(!text(&off).contains("Scout"));
    assert_eq!(latest_entry(&owner).await?.claimed_agent_name, None);

    let listing = call(&app, &stranger, "list_agents", json!({})).await;
    assert_eq!(structured(&listing)["reason"], "not_granted");
    assert!(!text(&listing).contains("Scout"));

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn list_agents_answers_quietly_only_while_the_connection_reaches_a_capability(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("lister@example.com").await?;
    let other = support::user("other-lister@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    agent(&owner, "Scout").await?;
    agent(&owner, "atlas").await?;
    let gone = agent(&owner, "Gone").await?;
    assert!(agents::delete(owner.id, gone.id).await?);
    agent(&other, "Stranger").await?;
    let work = space(&owner, "Work").await?;

    assert!(
        !support::tool_names(&app, &issued.token)
            .await
            .contains(&"list_agents".to_owned())
    );

    allow(&owner, &issued, probe::READ, GrantScope::Space(work)).await;
    assert!(support::tool_names(&app, &issued.token).await.is_empty());
    let off = call(&app, &issued, "list_agents", json!({})).await;
    assert_eq!(structured(&off)["reason"], "module_off");

    modules::turn(probe::KEY, Switch::On).await?;
    assert!(
        support::tool_names(&app, &issued.token)
            .await
            .contains(&"list_agents".to_owned())
    );
    modules::turn(probe::KEY, Switch::Off).await?;

    allow(&owner, &issued, notifications::SEND, GrantScope::Installation).await;
    assert!(
        support::tool_names(&app, &issued.token)
            .await
            .contains(&"list_agents".to_owned())
    );
    let before = entry_count(&owner).await?;
    let listed = call(&app, &issued, "list_agents", json!({ "purpose": "Pick my name" })).await;
    assert_eq!(
        structured(&listed),
        &json!({ "outcome": "listed", "agents": ["atlas", "Scout"] })
    );
    assert_eq!(entry_count(&owner).await?, before);

    let unexpected = call(&app, &issued, "list_agents", json!({ "name": "x" })).await;
    assert_eq!(structured(&unexpected)["reason"], "invalid_input");

    Ok(())
}

#[laravel::test(app = capped)]
async fn create_agent_needs_its_own_grant_and_refuses_duplicates_and_overflow(app: Application) -> laravel::Result<()> {
    let owner = support::user("creator@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;

    let ungranted = call(&app, &issued, "create_agent", json!({ "name": "Scout" })).await;
    assert_eq!(structured(&ungranted)["reason"], "not_granted");
    app.assert_database_count("agents", 0).await;

    let ask = grants::set(
        owner.id,
        issued.connection_id,
        agents::CREATE,
        GrantScope::Installation,
        GrantMode::Ask,
    )
    .await?;
    assert_eq!(ask, grants::Change::ModeNotSettable);

    allow(&owner, &issued, agents::CREATE, GrantScope::Installation).await;
    let created = call(
        &app,
        &issued,
        "create_agent",
        json!({ "name": "  Scout  ", "purpose": "I am new here" }),
    )
    .await;
    assert_eq!(structured(&created), &json!({ "outcome": "created", "agent": "Scout" }));
    app.assert_database_has(
        "agents",
        json!({
            "user_id": owner.id,
            "name": "Scout",
            "name_key": "scout",
            "created_by_connection_id": issued.connection_id,
        }),
    )
    .await;
    let entry = latest_entry(&owner).await?;
    assert_eq!(entry.capability.as_deref(), Some("agents.create"));
    assert_eq!(entry.outcome, Some(Outcome::Succeeded));
    assert_eq!(entry.claimed_purpose.as_deref(), Some("I am new here"));

    let duplicate = call(&app, &issued, "create_agent", json!({ "name": "SCOUT" })).await;
    assert_eq!(structured(&duplicate)["reason"], "already_exists");
    assert_eq!(latest_entry(&owner).await?.reason, Some(Reason::AlreadyExists));

    let blank = call(&app, &issued, "create_agent", json!({ "name": "   " })).await;
    assert_eq!(structured(&blank)["reason"], "invalid_input");
    assert!(
        text(&blank).contains("Enter a name for this agent."),
        "{}",
        text(&blank)
    );

    call(&app, &issued, "create_agent", json!({ "name": "Atlas" })).await;
    let duplicate_when_full = call(&app, &issued, "create_agent", json!({ "name": "atlas" })).await;
    assert_eq!(structured(&duplicate_when_full)["reason"], "already_exists");
    let overflow = call(&app, &issued, "create_agent", json!({ "name": "Third" })).await;
    assert_eq!(structured(&overflow)["reason"], "limit_reached");
    assert_eq!(latest_entry(&owner).await?.reason, Some(Reason::LimitReached));
    app.assert_database_count("agents", 2).await;

    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let full = app
        .post("/agents")
        .with_cookies_from(&signed_in)
        .json(json!({ "name": "Third" }))
        .await;
    full.assert_unprocessable();
    assert_eq!(
        errors(&full),
        vec!["You already have 2 agents, the most OS keeps. Delete one to add another.".to_owned()]
    );

    Ok(())
}

#[laravel::test(app = support::with_agents)]
async fn users_manage_only_their_own_agents_in_os(app: Application) -> laravel::Result<()> {
    let owner = support::user("agents-owner@example.com").await?;
    let stranger = support::user("agents-stranger@example.com").await?;
    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let stranger_session = support::sign_in(&app, &stranger.email, support::PASSWORD).await;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;

    let empty = app.get("/agents").with_cookies_from(&signed_in).await;
    assert_eq!(empty.header("cache-control"), Some("private, no-store"));
    let page = empty.assert_inertia();
    page.component("Agents");
    assert_eq!(page.prop("agents"), Some(&json!([])));
    assert_eq!(page.prop("limit"), Some(&json!(50)));

    app.post("/agents")
        .with_cookies_from(&signed_in)
        .json(json!({ "name": "Scout" }))
        .await
        .assert_redirect();
    let scout = Agent::query()
        .filter(Agent::user_id.eq(owner.id))
        .first()
        .await?
        .expect("the agent was created");
    assert_eq!(scout.created_by_connection_id, None);
    let atlas = Agent::query()
        .filter(Agent::id.eq(agents_via(&owner, &issued, "Atlas").await?))
        .first()
        .await?
        .expect("the agent was created");

    for (name, message) in [
        ("scout", "You already have an agent named “Scout”."),
        ("", "Enter a name for this agent."),
        (&*"x".repeat(65), "Use 64 characters or fewer."),
        ("Scout\u{202e}", "Use letters, numbers, spaces, and punctuation only."),
    ] {
        let refused = app
            .post("/agents")
            .with_cookies_from(&signed_in)
            .json(json!({ "name": name }))
            .await;
        refused.assert_unprocessable();
        assert_eq!(errors(&refused), vec![message.to_owned()], "{name:?}");
    }

    let listed = app.get("/agents").with_cookies_from(&signed_in).await.assert_inertia();
    let names: Vec<(String, Value)> = listed
        .prop("agents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|agent| {
            (
                agent["name"].as_str().unwrap_or_default().to_owned(),
                agent["createdVia"].clone(),
            )
        })
        .collect();
    assert_eq!(
        names,
        vec![
            ("Atlas".to_owned(), json!("Synthetic agent")),
            ("Scout".to_owned(), Value::Null)
        ]
    );

    let renamed_onto = app
        .put(format!("/agents/{}", atlas.id))
        .with_cookies_from(&signed_in)
        .json(json!({ "name": "SCOUT" }))
        .await;
    renamed_onto.assert_unprocessable();
    app.put(format!("/agents/{}", scout.id))
        .with_cookies_from(&signed_in)
        .json(json!({ "name": "scout" }))
        .await
        .assert_redirect();

    app.put(format!("/agents/{}", scout.id))
        .with_cookies_from(&stranger_session)
        .json(json!({ "name": "Mine" }))
        .await
        .assert_not_found();
    app.delete(format!("/agents/{}", scout.id))
        .with_cookies_from(&stranger_session)
        .await
        .assert_not_found();
    let strangers_page = app
        .get("/agents")
        .with_cookies_from(&stranger_session)
        .await
        .assert_inertia();
    assert_eq!(strangers_page.prop("agents"), Some(&json!([])));

    app.delete(format!("/agents/{}", scout.id))
        .with_cookies_from(&signed_in)
        .await
        .assert_redirect_to("/agents");
    app.delete(format!("/agents/{}", scout.id))
        .with_cookies_from(&signed_in)
        .await
        .assert_not_found();
    app.post("/agents")
        .with_cookies_from(&signed_in)
        .json(json!({ "name": "Scout" }))
        .await
        .assert_redirect();
    assert_eq!(
        Agent::query().filter(Agent::user_id.eq(owner.id)).count().await?,
        3,
        "the deleted agent stays as a tombstone and its name is free again"
    );

    User::query().filter(User::id.eq(owner.id)).delete().await?;
    assert_eq!(Agent::query().filter(Agent::user_id.eq(owner.id)).count().await?, 0);

    Ok(())
}

async fn agents_via(owner: &User, issued: &Issued, name: &str) -> laravel::Result<i64> {
    let name = Name::parse(name).expect("the test names a valid agent");
    match agents::create(owner.id, &name, Some(issued.connection_id)).await? {
        Saved::Saved(agent) => Ok(agent.id),
        other => panic!("creating the agent gave {other:?}"),
    }
}

pub struct ClaimsItsOwnAgent;

impl Attempt for ClaimsItsOwnAgent {
    type Output = ();

    fn is_valid(&self) -> bool {
        true
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, _admission: Admission) -> Finished<Self::Output> {
        Finished::Succeeded(())
    }
}

impl ToolCall for ClaimsItsOwnAgent {
    const NAME: &'static str = "claim_agent";
    const TITLE: &'static str = "Claim an agent";
    const ACTION: &'static str = "claim an agent";
    const NOTHING_DONE: &'static str = "Nothing happened.";

    fn describe() -> Tool {
        let input_schema = mcp::json_object(json!({
            "type": "object",
            "anyOf": [{ "properties": { "agent": { "type": "string" } } }]
        }));
        Tool::new(Self::NAME, "Claims its own agent argument.", input_schema)
    }

    fn parse(_arguments: JsonObject) -> (Claims, Self) {
        (Claims::default(), Self)
    }

    fn invalid(&self) -> String {
        String::new()
    }

    fn finished(_finished: Finished<Self::Output>) -> CallToolResult {
        mcp::reply_ok("", json!({}))
    }
}

#[laravel::test]
async fn os_refuses_to_boot_with_a_tool_that_declares_its_own_agent_argument() {
    let claimant = Module::new("claimant", "Claimant").capability(
        Capability::installation("claimant.claim", "Claim an agent", &[GrantMode::Allow]).tool::<ClaimsItsOwnAgent>(),
    );
    let error = app::testing::configure_shipping(vec![claimant])
        .with_env("MODULES", "claimant")
        .create()
        .boot()
        .await
        .expect_err("booting fails");
    let error = format!("{error:#}");
    assert!(
        error.contains(
            "tool `claim_agent` of capability `claimant.claim` declares its own `agent` argument, which belongs to OS"
        ),
        "{error}"
    );
}

#[laravel::test]
async fn os_refuses_to_boot_with_an_unusable_agent_limit() {
    for raw in ["0", "1001", "many", "-3"] {
        let error = app::testing::configure()
            .with_env("AGENTS_MAX_PER_USER", raw)
            .create()
            .boot()
            .await
            .expect_err("booting fails");
        let error = format!("{error:#}");
        assert!(
            error.contains("AGENTS_MAX_PER_USER must be a whole number from 1 to 1000"),
            "{raw}: {error}"
        );
    }
}

#[laravel::test(app = support::with_agents)]
async fn the_user_allows_a_connection_to_create_agents_from_its_permissions(app: Application) -> laravel::Result<()> {
    let owner = support::user("permits-creation@example.com").await?;
    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let url = format!("/connections/{}/grants/agents.create", issued.connection_id);

    let rows = support::listed(&app, &signed_in).await;
    assert_eq!(rows[0]["agentCreationAllowed"], false);
    assert!(
        !support::tool_names(&app, &issued.token)
            .await
            .contains(&"create_agent".to_owned())
    );

    app.put(&url)
        .with_cookies_from(&signed_in)
        .json(json!({ "mode": "allow" }))
        .await
        .assert_redirect();
    let rows = support::listed(&app, &signed_in).await;
    assert_eq!(rows[0]["agentCreationAllowed"], true);
    assert_eq!(rows[0]["notificationsAllowed"], false);
    assert!(
        support::tool_names(&app, &issued.token)
            .await
            .contains(&"create_agent".to_owned())
    );

    let ask = app
        .put(&url)
        .with_cookies_from(&signed_in)
        .json(json!({ "mode": "ask" }))
        .await;
    ask.assert_unprocessable();
    assert_eq!(
        ask.json()["errors"]["mode"],
        json!(["This permission can only be allowed or turned off."])
    );

    app.delete(&url).with_cookies_from(&signed_in).await.assert_redirect();
    let rows = support::listed(&app, &signed_in).await;
    assert_eq!(rows[0]["agentCreationAllowed"], false);
    let refused = call(&app, &issued, "create_agent", json!({ "name": "Scout" })).await;
    assert_eq!(structured(&refused)["reason"], "not_granted");

    Ok(())
}
