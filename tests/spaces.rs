mod support;

use std::time::Duration;

use app::agents::Issued;
use app::capabilities::Capability;
use app::clients::Client;
use app::gate::{Admission, Attempt, Claims, EntryId, Finished};
use app::grants::{self, Change, GrantScope};
use app::mcp::{self, ToolCall};
use app::models::{AuditEntry, Grant, GrantMode, Outcome, Reason, User};
use app::modules::{self, Module, Switch};
use app::notifications;
use app::spaces::{self, NameProblem, Saved, SpaceId, SpaceName};
use laravel::db::{self, Driver, values};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use rmcp::model::{CallToolResult, JsonObject, Tool};
use serde_json::Value;
use support::probe::{self, ProbeNote};
use support::{latest_entry, structured};

fn race_app() -> Application {
    support::race_app("spaces")
}

async fn space(owner: &User, name: &str) -> laravel::Result<SpaceId> {
    let name = SpaceName::parse(name).expect("the test names a valid Space");
    match spaces::create(owner.id, &name).await? {
        Saved::Saved(space) => Ok(SpaceId::new(space.id)),
        Saved::Duplicate(existing) => panic!("{existing} already exists"),
        Saved::Missing => panic!("a new Space can't be missing"),
    }
}

async fn allow(owner: &User, issued: &Issued, capability: app::capabilities::CapabilityKey, space: SpaceId) {
    let change = grants::set(
        owner.id,
        issued.connection_id,
        capability,
        GrantScope::Space(space),
        GrantMode::Allow,
    )
    .await
    .expect("the grant is saved");
    assert_eq!(change, Change::Applied);
}

fn text(response: &Value) -> String {
    response["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

async fn notes_in(owner: &User, space: SpaceId) -> laravel::Result<Vec<ProbeNote>> {
    ProbeNote::query()
        .filter(ProbeNote::user_id.eq(owner.id) & ProbeNote::space_id.eq(space.get()))
        .order_by(ProbeNote::id.asc())
        .get()
        .await
}

async fn write(app: &Application, token: &str, arguments: Value) -> Value {
    let (status, response) = support::call_tool(app, token, probe::TOOL, arguments).await;
    assert_eq!(status, StatusCode::OK);
    response
}

async fn read(app: &Application, token: &str, arguments: Value) -> Value {
    let (status, response) = support::call_tool(app, token, probe::READ_TOOL, arguments).await;
    assert_eq!(status, StatusCode::OK);
    response
}

async fn list_spaces(app: &Application, token: &str) -> Value {
    let (status, response) = support::call_tool(app, token, "list_spaces", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    response
}

fn errors(response: &TestResponse, field: &str) -> Vec<String> {
    response.json()["errors"][field]
        .as_array()
        .map(|messages| {
            messages
                .iter()
                .filter_map(|message| message.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn space_names_fold_unicode_case_and_whitespace_into_one_key() {
    let key = |raw: &str| SpaceName::parse(raw).map(|name| name.key().to_owned());
    let shown = |raw: &str| SpaceName::parse(raw).map(|name| name.as_str().to_owned());

    assert_eq!(key("Café"), key("Cafe\u{301}"));
    assert_eq!(key("MAMASAN"), key("mamasan"));
    assert_eq!(key("  Mama \t  San \n"), key("mama san"));
    assert_eq!(key("ÖLÇEK"), key("ölçek"));
    assert_eq!(key("Proyectos\u{a0}2026"), key("proyectos 2026"));
    assert_ne!(key("Personal"), key("Personal 2"));

    assert_eq!(shown("  Mama \t  San ").as_deref(), Ok("Mama San"));
    assert_eq!(shown("Cafe\u{301}").as_deref(), Ok("Café"));

    assert_eq!(SpaceName::parse("   ").err(), Some(NameProblem::Blank));
    assert_eq!(SpaceName::parse(&"a".repeat(65)).err(), Some(NameProblem::TooLong));
    assert!(SpaceName::parse(&"ñ".repeat(64)).is_ok());
    assert_eq!(
        SpaceName::parse("Work\u{7}").err(),
        Some(NameProblem::ForbiddenCharacters)
    );
    assert_eq!(
        SpaceName::parse("Work\u{202e}").err(),
        Some(NameProblem::ForbiddenCharacters)
    );
}

#[laravel::test(app = support::with_agents)]
async fn users_create_rename_and_delete_their_own_spaces(app: Application) -> laravel::Result<()> {
    let owner = support::user("spaces-owner@example.com").await?;
    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;

    let empty = app.get("/spaces").with_cookies_from(&signed_in).await;
    let page = empty.assert_inertia();
    page.component("Spaces");
    assert_eq!(page.prop("spaces"), Some(&json!([])));
    assert_eq!(page.prop("capabilities"), Some(&json!([])));
    assert_eq!(empty.header("cache-control"), Some("private, no-store"));

    let created = app
        .post("/spaces")
        .with_cookies_from(&signed_in)
        .json(json!({ "name": "  Mamasan  " }))
        .await;
    let id = spaces::list(owner.id).await?[0].id;
    created.assert_redirect_to(format!("/spaces/{id}"));
    app.assert_database_has(
        "spaces",
        json!({ "id": id, "user_id": owner.id, "name": "Mamasan", "name_key": "mamasan" }),
    )
    .await;

    for duplicate in ["mamasan", "MAMASAN", "  Mamasan ", "Mamasan"] {
        let refused = app
            .post("/spaces")
            .with_cookies_from(&signed_in)
            .json(json!({ "name": duplicate }))
            .await;
        refused.assert_unprocessable();
        assert_eq!(
            errors(&refused, "name"),
            vec!["You already have a Space named “Mamasan”.".to_owned()]
        );
    }

    for (name, message) in [
        ("", "Enter a name for this Space."),
        ("   ", "Enter a name for this Space."),
        (&*"x".repeat(65), "Use 64 characters or fewer."),
    ] {
        let refused = app
            .post("/spaces")
            .with_cookies_from(&signed_in)
            .json(json!({ "name": name }))
            .await;
        refused.assert_unprocessable();
        assert_eq!(errors(&refused, "name"), vec![message.to_owned()]);
    }
    app.assert_database_count("spaces", 1).await;

    let shown = app.get(format!("/spaces/{id}")).with_cookies_from(&signed_in).await;
    assert_eq!(shown.assert_inertia().prop("selectedSpaceId"), Some(&json!(id)));

    app.put(format!("/spaces/{id}"))
        .with_cookies_from(&signed_in)
        .json(json!({ "name": "MamaSan" }))
        .await
        .assert_redirect();
    app.assert_database_has("spaces", json!({ "id": id, "name": "MamaSan" }))
        .await;

    let other = space(&owner, "Personal").await?;
    let clash = app
        .put(format!("/spaces/{}", other.get()))
        .with_cookies_from(&signed_in)
        .json(json!({ "name": "mamasan" }))
        .await;
    clash.assert_unprocessable();
    assert_eq!(
        errors(&clash, "name"),
        vec!["You already have a Space named “MamaSan”.".to_owned()]
    );

    app.delete(format!("/spaces/{id}"))
        .with_cookies_from(&signed_in)
        .await
        .assert_redirect_to("/spaces");
    app.assert_database_missing("spaces", json!({ "id": id })).await;
    app.get(format!("/spaces/{id}"))
        .with_cookies_from(&signed_in)
        .await
        .assert_not_found();
    app.delete(format!("/spaces/{id}"))
        .with_cookies_from(&signed_in)
        .await
        .assert_not_found();

    let recreated = app
        .post("/spaces")
        .with_cookies_from(&signed_in)
        .json(json!({ "name": "Mamasan" }))
        .await;
    let new_id = spaces::list(owner.id)
        .await?
        .into_iter()
        .find(|space| space.name == "Mamasan")
        .map(|space| space.id)
        .unwrap_or_default();
    recreated.assert_redirect_to(format!("/spaces/{new_id}"));
    assert!(new_id > id, "deleted Space ids are never reused");

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn no_user_can_see_or_change_another_users_spaces(app: Application) -> laravel::Result<()> {
    let alice = support::user("spaces-alice@example.com").await?;
    let bob = support::user("spaces-bob@example.com").await?;
    let alice_space = space(&alice, "Mamasan").await?;
    let bob_space = space(&bob, "Mamasan").await?;
    let alice_conn = support::connection(&alice, Client::ClaudeAi, 30).await?;
    let bob_conn = support::connection(&bob, Client::ClaudeAi, 30).await?;
    let bob_in = support::sign_in(&app, &bob.email, support::PASSWORD).await;
    let id = alice_space.get();

    app.get(format!("/spaces/{id}"))
        .with_cookies_from(&bob_in)
        .await
        .assert_not_found();
    app.put(format!("/spaces/{id}"))
        .with_cookies_from(&bob_in)
        .json(json!({ "name": "Taken" }))
        .await
        .assert_not_found();
    app.delete(format!("/spaces/{id}"))
        .with_cookies_from(&bob_in)
        .await
        .assert_not_found();
    let listed = app.get("/spaces").with_cookies_from(&bob_in).await;
    let listed = listed.assert_inertia();
    assert_eq!(
        listed.prop("spaces"),
        Some(&json!([{ "id": bob_space.get(), "name": "Mamasan" }]))
    );

    let foreign_space = format!("/connections/{}/spaces/{id}/grants/probe.write", bob_conn.connection_id);
    app.put(&foreign_space)
        .with_cookies_from(&bob_in)
        .json(json!({ "mode": "allow" }))
        .await
        .assert_not_found();
    let foreign_connection = format!(
        "/connections/{}/spaces/{}/grants/probe.write",
        alice_conn.connection_id,
        bob_space.get()
    );
    app.put(&foreign_connection)
        .with_cookies_from(&bob_in)
        .json(json!({ "mode": "allow" }))
        .await
        .assert_not_found();
    app.get(format!("/connections/{}/spaces", alice_conn.connection_id))
        .with_cookies_from(&bob_in)
        .await
        .assert_not_found();
    app.delete(format!("/connections/{}/spaces/{id}", bob_conn.connection_id))
        .with_cookies_from(&bob_in)
        .await
        .assert_not_found();
    app.assert_database_empty("grants").await;

    let now = laravel::now().timestamp();
    let smuggled = db::table("grants")
        .insert(values! {
            user_id: bob.id,
            connection_id: bob_conn.connection_id,
            capability: "probe.write",
            mode: "allow",
            space_id: id,
            created_at: now,
            updated_at: now,
        })
        .await;
    assert!(smuggled.is_err(), "a grant can't point at another user's Space");

    modules::turn(probe::KEY, Switch::On).await?;
    allow(&bob, &bob_conn, probe::WRITE, bob_space).await;
    let refused = write(
        &app,
        &bob_conn.token,
        json!({ "space": id, "body": "Into Alice's Space" }),
    )
    .await;
    assert_eq!(structured(&refused)["reason"], "not_granted");
    assert!(notes_in(&alice, alice_space).await?.is_empty());

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn the_schema_scopes_grants_and_space_owned_rows_to_their_user(_app: Application) -> laravel::Result<()> {
    let owner = support::user("schema@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let mamasan = space(&owner, "Mamasan").await?;
    let now = laravel::now().timestamp();
    let row = |capability: &'static str, space: Option<i64>| {
        values! {
            user_id: owner.id,
            connection_id: issued.connection_id,
            capability: capability,
            mode: "allow",
            space_id: space,
            created_at: now,
            updated_at: now,
        }
    };

    assert_eq!(
        db::table("grants")
            .insert_or_ignore(row("notifications.send", None))
            .await?,
        1
    );
    assert_eq!(
        db::table("grants")
            .insert_or_ignore(row("notifications.send", None))
            .await?,
        0
    );
    assert!(
        db::table("grants")
            .insert(row("notifications.send", None))
            .await
            .is_err()
    );
    assert_eq!(
        db::table("grants")
            .insert_or_ignore(row("probe.write", Some(mamasan.get())))
            .await?,
        1
    );
    assert_eq!(
        db::table("grants")
            .insert_or_ignore(row("probe.write", Some(mamasan.get())))
            .await?,
        0
    );
    assert_eq!(db::table("grants").insert_or_ignore(row("probe.write", None)).await?, 1);
    assert!(
        db::table("grants")
            .insert(row("probe.read", Some(mamasan.get() + 1000)))
            .await
            .is_err()
    );

    let duplicate_name = db::table("spaces")
        .insert(values! {
            user_id: owner.id,
            name: "MAMASAN",
            name_key: "mamasan",
            created_at: now,
            updated_at: now,
        })
        .await;
    assert!(duplicate_name.is_err());

    let orphan_note = db::table("probe_notes")
        .insert(values! {
            user_id: owner.id,
            space_id: mamasan.get() + 1000,
            body: "Nowhere",
            created_at: now,
            updated_at: now,
        })
        .await;
    assert!(orphan_note.is_err());

    db::table("audit_entries")
        .insert(values! {
            user_id: owner.id,
            inbox_position: app::inbox::next_position(owner.id).await?,
            connection_id: issued.connection_id,
            capability: "probe.write",
            outcome: "succeeded",
            started_at: now,
            finished_at: now,
            space_id: mamasan.get() + 1000,
            space_name: "Deleted long ago",
        })
        .await?;

    let driver = db::default_connection()?.driver();
    let tables: Vec<String> = match driver {
        Driver::Postgres => {
            db::query!(
                "SELECT table_name::text FROM information_schema.columns WHERE column_name = 'space_id' AND table_schema = current_schema() ORDER BY table_name"
            )
            .select_as()
            .await?
        }
        _ => {
            db::query!(
                "SELECT m.name FROM sqlite_master m JOIN pragma_table_info(m.name) p WHERE m.type = 'table' AND p.name = 'space_id' ORDER BY m.name"
            )
            .select_as()
            .await?
        }
    };
    assert_eq!(
        tables,
        vec!["audit_entries", "grants", "probe_notes", "transfer_tickets"]
    );

    for table in tables {
        let cascades = space_foreign_key_cascades(driver, &table).await?;
        if table == "audit_entries" {
            assert!(
                !cascades,
                "audit entries keep their Space snapshot without a foreign key"
            );
        } else {
            assert!(
                cascades,
                "{table} needs a cascading (user_id, space_id) foreign key to spaces"
            );
        }
    }

    Ok(())
}

async fn space_foreign_key_cascades(driver: Driver, table: &str) -> laravel::Result<bool> {
    let rows: Vec<String> = match driver {
        Driver::Postgres => {
            db::query!(
                "SELECT pg_get_constraintdef(c.oid) FROM pg_constraint c JOIN pg_class t ON t.oid = c.conrelid WHERE c.contype = 'f' AND t.relname = {table}"
            )
            .select_as()
            .await?
        }
        _ => {
            let rows: Vec<(i64, String, String, String, String)> = db::query!(
                "SELECT id, \"table\", \"from\", COALESCE(\"to\", ''), on_delete FROM pragma_foreign_key_list({table}) ORDER BY id, seq"
            )
            .select_as()
            .await?;
            let mut keys: Vec<String> = Vec::new();
            for (id, parent, from, to, on_delete) in rows {
                let entry = format!("{id}:{parent}:{on_delete}");
                if let Some(existing) = keys.iter_mut().find(|key| key.starts_with(&entry)) {
                    existing.push_str(&format!(",{from}>{to}"));
                } else {
                    keys.push(format!("{entry}|{from}>{to}"));
                }
            }
            return Ok(keys.iter().any(|key| {
                key.contains(":spaces:CASCADE")
                    && key.contains("user_id>user_id")
                    && key.contains("space_id>id")
            }));
        }
    };

    Ok(rows
        .iter()
        .any(|definition| definition.contains("(user_id, space_id) REFERENCES spaces(user_id, id) ON DELETE CASCADE")))
}

#[laravel::test(app = support::with_probe)]
async fn core_owns_the_space_argument_of_every_space_tool(app: Application) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("schema-injection@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let mamasan = space(&owner, "Mamasan").await?;
    allow(&owner, &issued, probe::WRITE, mamasan).await;
    allow(&owner, &issued, probe::READ, mamasan).await;

    let (_, listed) = support::rpc(
        &app,
        &issued.token,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await;
    let tools = listed["result"]["tools"].as_array().cloned().unwrap_or_default();
    let tool = |name: &str| {
        tools
            .iter()
            .find(|tool| tool["name"] == name)
            .cloned()
            .unwrap_or_default()
    };
    let names: Vec<&str> = tools.iter().filter_map(|tool| tool["name"].as_str()).collect();
    assert_eq!(
        names,
        vec![
            "list_spaces",
            probe::READ_TOOL,
            probe::COUNT_TOOL,
            probe::TOOL,
            probe::DELETE_TOOL
        ]
    );

    let write_schema = &tool(probe::TOOL)["inputSchema"];
    assert_eq!(write_schema["properties"]["space"]["type"], "integer");
    assert_eq!(write_schema["required"], json!(["body", "space"]));
    let delete_schema = &tool(probe::DELETE_TOOL)["inputSchema"];
    assert_eq!(delete_schema["properties"]["space"]["type"], "integer");
    assert_eq!(delete_schema["required"], json!(["id", "space"]));
    let read_schema = &tool(probe::READ_TOOL)["inputSchema"];
    assert_eq!(read_schema["properties"]["space"]["type"], "integer");
    assert!(read_schema.get("required").is_none());
    let count_schema = &tool(probe::COUNT_TOOL)["inputSchema"];
    assert_eq!(count_schema["properties"]["space"]["type"], "integer");
    assert!(count_schema.get("required").is_none());
    assert!(tool("list_spaces")["inputSchema"]["properties"].get("space").is_none());

    Ok(())
}

pub struct ClaimsItsOwnSpace;

impl Attempt for ClaimsItsOwnSpace {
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

impl ToolCall for ClaimsItsOwnSpace {
    const NAME: &'static str = "claim_space";
    const TITLE: &'static str = "Claim a Space";
    const ACTION: &'static str = "claim a Space";
    const NOTHING_DONE: &'static str = "Nothing happened.";

    fn describe() -> Tool {
        let input_schema = mcp::json_object(json!({
            "type": "object",
            "properties": { "space": { "type": "string" } }
        }));
        Tool::new(Self::NAME, "Claims its own space argument.", input_schema)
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
async fn a_module_tool_cannot_declare_its_own_space_argument() {
    let claimant = Module::new("claimant", "Claimant").capability(
        Capability::installation("claimant.claim", "Claim a Space", &[GrantMode::Allow]).tool::<ClaimsItsOwnSpace>(),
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
            "tool `claim_space` of capability `claimant.claim` declares its own `space` argument, which belongs to OS"
        ),
        "{error}"
    );

    struct ClaimsSpaceInAllOf;
    impl Attempt for ClaimsSpaceInAllOf {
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
    impl ToolCall for ClaimsSpaceInAllOf {
        const NAME: &'static str = "claim_space_all_of";
        const TITLE: &'static str = "Claim a Space";
        const ACTION: &'static str = "claim a Space";
        const NOTHING_DONE: &'static str = "Nothing happened.";
        fn describe() -> Tool {
            let input_schema = mcp::json_object(json!({
                "type": "object",
                "allOf": [{
                    "properties": { "space": { "type": "string" } },
                    "required": ["space"]
                }]
            }));
            Tool::new(Self::NAME, "Claims space inside allOf.", input_schema)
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

    let composed = Module::new("composed", "Composed").capability(
        Capability::in_spaces("composed.claim", "Claim a Space", &[GrantMode::Allow])
            .tool::<ClaimsSpaceInAllOf>(app::capabilities::Naming::Required),
    );
    let composed_error = app::testing::configure_shipping(vec![composed])
        .with_env("MODULES", "composed")
        .create()
        .boot()
        .await
        .expect_err("booting fails");
    let composed_error = format!("{composed_error:#}");
    assert!(
        composed_error.contains(
            "tool `claim_space_all_of` of capability `composed.claim` declares its own `space` argument, which belongs to OS"
        ),
        "{composed_error}"
    );

    struct ClaimsSpaceByPattern;
    impl Attempt for ClaimsSpaceByPattern {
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
    impl ToolCall for ClaimsSpaceByPattern {
        const NAME: &'static str = "claim_space_pattern";
        const TITLE: &'static str = "Claim a Space";
        const ACTION: &'static str = "claim a Space";
        const NOTHING_DONE: &'static str = "Nothing happened.";
        fn describe() -> Tool {
            let input_schema = mcp::json_object(json!({
                "type": "object",
                "patternProperties": {
                    "^space$": { "type": "string" }
                }
            }));
            Tool::new(Self::NAME, "Claims space via patternProperties.", input_schema)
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

    let patterned = Module::new("patterned", "Patterned").capability(
        Capability::in_spaces("patterned.claim", "Claim a Space", &[GrantMode::Allow])
            .tool::<ClaimsSpaceByPattern>(app::capabilities::Naming::Required),
    );
    let patterned_error = app::testing::configure_shipping(vec![patterned])
        .with_env("MODULES", "patterned")
        .create()
        .boot()
        .await
        .expect_err("booting fails");
    let patterned_error = format!("{patterned_error:#}");
    assert!(
        patterned_error.contains(
            "tool `claim_space_pattern` of capability `patterned.claim` declares its own `space` argument, which belongs to OS"
        ),
        "{patterned_error}"
    );

    struct ClaimsSpaceViaRootRef;
    impl Attempt for ClaimsSpaceViaRootRef {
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
    impl ToolCall for ClaimsSpaceViaRootRef {
        const NAME: &'static str = "claim_space_root_ref";
        const TITLE: &'static str = "Claim a Space";
        const ACTION: &'static str = "claim a Space";
        const NOTHING_DONE: &'static str = "Nothing happened.";
        fn describe() -> Tool {
            let input_schema = mcp::json_object(json!({
                "type": "object",
                "allOf": [{ "$ref": "#/$defs/WithSpace" }],
                "$defs": {
                    "WithSpace": {
                        "type": "object",
                        "properties": { "space": { "type": "string" } }
                    }
                }
            }));
            Tool::new(Self::NAME, "Claims space via root $ref.", input_schema)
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

    let root_ref = Module::new("rootref", "RootRef").capability(
        Capability::in_spaces("rootref.claim", "Claim a Space", &[GrantMode::Allow])
            .tool::<ClaimsSpaceViaRootRef>(app::capabilities::Naming::Required),
    );
    let root_ref_error = app::testing::configure_shipping(vec![root_ref])
        .with_env("MODULES", "rootref")
        .create()
        .boot()
        .await
        .expect_err("booting fails");
    let root_ref_error = format!("{root_ref_error:#}");
    assert!(
        root_ref_error.contains(
            "tool `claim_space_root_ref` of capability `rootref.claim` declares its own `space` argument, which belongs to OS"
        ),
        "{root_ref_error}"
    );

    struct NestedSpaceInDefs;
    impl Attempt for NestedSpaceInDefs {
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
    impl ToolCall for NestedSpaceInDefs {
        const NAME: &'static str = "nested_space_in_defs";
        const TITLE: &'static str = "Record metadata";
        const ACTION: &'static str = "record metadata";
        const NOTHING_DONE: &'static str = "Nothing happened.";
        fn describe() -> Tool {
            let input_schema = mcp::json_object(json!({
                "type": "object",
                "properties": {
                    "metadata": { "$ref": "#/$defs/Metadata" }
                },
                "patternProperties": {
                    "^meta_": { "type": "string" }
                },
                "$defs": {
                    "Metadata": {
                        "type": "object",
                        "properties": { "space": { "type": "string" } }
                    }
                }
            }));
            Tool::new(Self::NAME, "Uses space inside nested $defs only.", input_schema)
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

    let nested_capability: Capability = Capability::in_spaces("nested.record", "Record metadata", &[GrantMode::Allow])
        .tool::<NestedSpaceInDefs>(app::capabilities::Naming::Required)
        .into();
    let nested_schema = nested_capability.tools()[0].describe().input_schema;
    assert_eq!(nested_schema["properties"]["space"]["type"], "integer");
    assert_eq!(nested_schema["properties"]["metadata"]["$ref"], "#/$defs/Metadata");
    assert!(
        nested_schema["required"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item == "space"))
    );

    let nested = Module::new("nested", "Nested").capability(nested_capability);
    app::testing::configure_shipping(vec![nested])
        .with_env("MODULES", "nested")
        .create()
        .boot()
        .await
        .expect("nested $defs space field and non-matching patternProperties should boot");
}

#[laravel::test(app = support::with_probe)]
async fn a_granted_write_lands_in_its_space_and_the_audit_records_the_verified_space(
    app: Application,
) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("space-write@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let mamasan = space(&owner, "Mamasan").await?;
    let personal = space(&owner, "Personal").await?;
    allow(&owner, &issued, probe::WRITE, mamasan).await;

    let written = write(
        &app,
        &issued.token,
        json!({ "space": mamasan.get(), "body": "Pagination notes" }),
    )
    .await;
    assert_eq!(structured(&written)["outcome"], "written");
    let notes = notes_in(&owner, mamasan).await?;
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].body, "Pagination notes");
    assert!(notes_in(&owner, personal).await?.is_empty());

    let entry = latest_entry(&owner).await?;
    assert_eq!(entry.outcome, Some(Outcome::Succeeded));
    assert_eq!(entry.space_id, Some(mamasan.get()));
    assert_eq!(entry.space_name.as_deref(), Some("Mamasan"));

    let invalid = write(&app, &issued.token, json!({ "space": mamasan.get(), "body": " " })).await;
    assert_eq!(structured(&invalid)["reason"], "invalid_input");
    let entry = latest_entry(&owner).await?;
    assert_eq!(entry.reason, Some(Reason::InvalidInput));
    assert_eq!(entry.space_id, Some(mamasan.get()));

    modules::turn(probe::KEY, Switch::Off).await?;
    let off = write(
        &app,
        &issued.token,
        json!({ "space": mamasan.get(), "body": "While off" }),
    )
    .await;
    assert_eq!(structured(&off)["reason"], "module_off");
    let entry = latest_entry(&owner).await?;
    assert_eq!(entry.reason, Some(Reason::ModuleOff));
    assert_eq!(entry.space_name.as_deref(), Some("Mamasan"));

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn every_unverifiable_space_is_refused_identically_without_leaking_it(app: Application) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("uniform@example.com").await?;
    let stranger = support::user("uniform-stranger@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let granted = space(&owner, "Granted").await?;
    let ungranted = space(&owner, "Ungranted").await?;
    let doomed = space(&owner, "Doomed").await?;
    let foreign = space(&stranger, "Foreign").await?;
    allow(&owner, &issued, probe::WRITE, granted).await;
    allow(&owner, &issued, probe::WRITE, doomed).await;
    assert!(spaces::delete(owner.id, doomed.get()).await?);

    let cases = [
        json!({ "body": "Ungranted", "space": ungranted.get() }),
        json!({ "body": "Deleted", "space": doomed.get() }),
        json!({ "body": "Foreign", "space": foreign.get() }),
        json!({ "body": "Never existed", "space": foreign.get() + 1000 }),
        json!({ "body": "Malformed", "space": granted.get().to_string() }),
        json!({ "body": "Negative", "space": -granted.get() }),
        json!({ "body": "Fraction", "space": 1.5 }),
        json!({ "body": "Null", "space": null }),
        json!({ "body": "Missing" }),
    ];

    let mut answers = Vec::new();
    for case in cases {
        let refused = write(&app, &issued.token, case).await;
        let entry = latest_entry(&owner).await?;
        assert_eq!(entry.outcome, Some(Outcome::Refused));
        assert_eq!(entry.reason, Some(Reason::NotGranted));
        assert_eq!(entry.capability.as_deref(), Some("probe.write"));
        assert_eq!(entry.space_id, None);
        assert_eq!(entry.space_name, None);
        answers.push(refused["result"].clone());
    }
    assert!(answers.windows(2).all(|pair| pair[0] == pair[1]), "{answers:#?}");
    assert_eq!(answers[0]["structuredContent"]["reason"], "not_granted");
    let said = answers[0]["content"][0]["text"].as_str().unwrap_or_default();
    assert!(said.contains("Call list_spaces"), "{said}");
    assert!(!said.contains("Ungranted") && !said.contains("Foreign"), "{said}");

    assert_eq!(
        ProbeNote::query()
            .filter(ProbeNote::user_id.eq(owner.id))
            .count()
            .await?,
        0
    );

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn list_spaces_appears_only_for_connections_that_reach_a_space_on_an_enabled_module(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("discovery@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let mamasan = space(&owner, "Mamasan").await?;
    let personal = space(&owner, "Personal").await?;
    space(&owner, "Closed").await?;

    assert!(support::tool_names(&app, &issued.token).await.is_empty());
    let none = list_spaces(&app, &issued.token).await;
    assert_eq!(structured(&none)["outcome"], "refused");
    assert_eq!(structured(&none)["reason"], "not_granted");
    let entry = latest_entry(&owner).await?;
    assert_eq!(entry.capability.as_deref(), Some("spaces.list"));
    assert_eq!(entry.reason, Some(Reason::NotGranted));

    allow(&owner, &issued, probe::WRITE, mamasan).await;
    allow(&owner, &issued, probe::READ, mamasan).await;
    allow(&owner, &issued, probe::READ, personal).await;

    assert!(support::tool_names(&app, &issued.token).await.is_empty());
    let off = list_spaces(&app, &issued.token).await;
    assert_eq!(structured(&off)["reason"], "module_off");
    assert_eq!(latest_entry(&owner).await?.reason, Some(Reason::ModuleOff));

    modules::turn(probe::KEY, Switch::On).await?;
    assert_eq!(
        support::tool_names(&app, &issued.token).await,
        vec![
            "list_spaces",
            probe::READ_TOOL,
            probe::COUNT_TOOL,
            probe::TOOL,
            probe::DELETE_TOOL
        ]
    );
    let listed = list_spaces(&app, &issued.token).await;
    assert_eq!(listed["result"]["isError"], false);
    assert_eq!(
        structured(&listed)["spaces"],
        json!([
            {
                "id": mamasan.get(),
                "name": "Mamasan",
                "capabilities": ["probe.write", "probe.read"],
                "tools": [probe::READ_TOOL, probe::COUNT_TOOL, probe::TOOL, probe::DELETE_TOOL]
            },
            {
                "id": personal.get(),
                "name": "Personal",
                "capabilities": ["probe.read"],
                "tools": [probe::READ_TOOL, probe::COUNT_TOOL]
            },
        ])
    );
    assert!(text(&listed).contains("Mamasan (id"), "{}", text(&listed));
    let entry = latest_entry(&owner).await?;
    assert_eq!(entry.capability.as_deref(), Some("spaces.list"));
    assert_eq!(entry.tool.as_deref(), Some("list_spaces"));
    assert_eq!(entry.outcome, Some(Outcome::Succeeded));
    assert_eq!(entry.space_id, None);

    let (_, invalid) = support::call_tool(&app, &issued.token, "list_spaces", json!({ "space": 1 })).await;
    assert_eq!(structured(&invalid)["reason"], "invalid_input");

    grants::set(
        owner.id,
        issued.connection_id,
        notifications::SEND,
        GrantScope::Installation,
        GrantMode::Allow,
    )
    .await?;
    modules::turn(probe::KEY, Switch::Off).await?;
    assert_eq!(
        support::tool_names(&app, &issued.token).await,
        vec!["send_notification"]
    );

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn an_optional_space_read_filters_in_sql_before_counting_and_never_widens(
    app: Application,
) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("multi-read@example.com").await?;
    let stranger = support::user("multi-read-stranger@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let a = space(&owner, "Alpha").await?;
    let b = space(&owner, "Beta").await?;
    let c = space(&owner, "Gamma").await?;
    let theirs = space(&stranger, "Theirs").await?;
    allow(&owner, &issued, probe::READ, a).await;
    allow(&owner, &issued, probe::READ, b).await;

    let now = laravel::now().timestamp();
    for (user, space, body) in [
        (owner.id, a, "a1"),
        (owner.id, b, "b1"),
        (owner.id, a, "a2"),
        (owner.id, c, "c1"),
        (stranger.id, theirs, "t1"),
        (owner.id, c, "c2"),
    ] {
        db::table("probe_notes")
            .insert(values! {
                user_id: user,
                space_id: space.get(),
                body: body,
                created_at: now,
                updated_at: now,
            })
            .await?;
    }

    let every = read(&app, &issued.token, json!({ "limit": 1 })).await;
    assert_eq!(structured(&every)["outcome"], "read");
    assert_eq!(structured(&every)["total"], 3);
    assert_eq!(structured(&every)["notes"][0]["body"], "a2");
    let entry = latest_entry(&owner).await?;
    assert_eq!(entry.capability.as_deref(), Some("probe.read"));
    assert_eq!(entry.space_id, None);

    let only_b = read(&app, &issued.token, json!({ "space": b.get() })).await;
    assert_eq!(structured(&only_b)["total"], 1);
    assert_eq!(structured(&only_b)["notes"][0]["body"], "b1");
    assert_eq!(latest_entry(&owner).await?.space_name.as_deref(), Some("Beta"));

    for explicit in [
        json!({ "space": c.get() }),
        json!({ "space": theirs.get() }),
        json!({ "space": "everything" }),
        json!({ "space": 0 }),
    ] {
        let refused = read(&app, &issued.token, explicit).await;
        assert_eq!(structured(&refused)["reason"], "not_granted");
        assert!(structured(&refused).get("notes").is_none());
    }

    let ungranted = support::connection(&owner, Client::Codex, 30).await?;
    let refused = read(&app, &ungranted.token, json!({})).await;
    assert_eq!(structured(&refused)["reason"], "not_granted");

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn every_grant_reader_ignores_rows_of_the_wrong_scope(app: Application) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("scope-shape@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let mamasan = space(&owner, "Mamasan").await?;
    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let now = laravel::now().timestamp();
    for (capability, space) in [("notifications.send", Some(mamasan.get())), ("probe.write", None)] {
        db::table("grants")
            .insert(values! {
                user_id: owner.id,
                connection_id: issued.connection_id,
                capability: capability,
                mode: "allow",
                space_id: space,
                created_at: now,
                updated_at: now,
            })
            .await?;
    }

    assert!(support::tool_names(&app, &issued.token).await.is_empty());
    let permissions = grants::permissions(owner.id, issued.connection_id)
        .await?
        .unwrap_or_default();
    assert_eq!(permissions.len(), 1);
    assert_eq!(permissions[0].capability, "notifications.send");
    assert_eq!(permissions[0].mode, None);
    assert!(grants::notifications_allowed_by_connection(owner.id).await?.is_empty());
    assert_eq!(
        grants::space_permissions(owner.id, issued.connection_id).await?,
        Some(Vec::new())
    );
    let rows = support::listed(&app, &signed_in).await;
    assert_eq!(rows[0]["notificationsAllowed"], false);

    let (_, notified) = support::call_tool(
        &app,
        &issued.token,
        "send_notification",
        json!({ "message": "Wrong scope" }),
    )
    .await;
    assert_eq!(structured(&notified)["reason"], "not_granted");
    let unscoped = write(
        &app,
        &issued.token,
        json!({ "space": mamasan.get(), "body": "Wrong scope" }),
    )
    .await;
    assert_eq!(structured(&unscoped)["reason"], "not_granted");

    assert_eq!(
        grants::set(
            owner.id,
            issued.connection_id,
            probe::WRITE,
            GrantScope::Installation,
            GrantMode::Allow
        )
        .await?,
        Change::ScopeMismatch
    );
    assert_eq!(
        grants::set(
            owner.id,
            issued.connection_id,
            notifications::SEND,
            GrantScope::Space(mamasan),
            GrantMode::Allow
        )
        .await?,
        Change::ScopeMismatch
    );
    assert_eq!(
        grants::set(
            owner.id,
            issued.connection_id,
            spaces::LIST,
            GrantScope::Installation,
            GrantMode::Allow
        )
        .await?,
        Change::ScopeMismatch
    );
    app.put(format!("/connections/{}/grants/probe.write", issued.connection_id))
        .with_cookies_from(&signed_in)
        .json(json!({ "mode": "allow" }))
        .await
        .assert_not_found();
    app.put(format!(
        "/connections/{}/spaces/{}/grants/notifications.send",
        issued.connection_id,
        mamasan.get()
    ))
    .with_cookies_from(&signed_in)
    .json(json!({ "mode": "allow" }))
    .await
    .assert_not_found();

    app.put(format!(
        "/connections/{}/grants/notifications.send",
        issued.connection_id
    ))
    .with_cookies_from(&signed_in)
    .json(json!({ "mode": "allow" }))
    .await
    .assert_redirect();
    app.put(format!(
        "/connections/{}/spaces/{}/grants/probe.write",
        issued.connection_id,
        mamasan.get()
    ))
    .with_cookies_from(&signed_in)
    .json(json!({ "mode": "allow" }))
    .await
    .assert_redirect();
    let modes: Vec<(String, Option<i64>, GrantMode)> = Grant::query()
        .filter(Grant::user_id.eq(owner.id))
        .order_by(Grant::id.asc())
        .get()
        .await?
        .into_iter()
        .map(|grant| (grant.capability, grant.space_id, grant.mode))
        .collect();
    assert_eq!(
        modes,
        vec![
            ("notifications.send".to_owned(), Some(mamasan.get()), GrantMode::Allow),
            ("probe.write".to_owned(), None, GrantMode::Allow),
            ("notifications.send".to_owned(), None, GrantMode::Allow),
            ("probe.write".to_owned(), Some(mamasan.get()), GrantMode::Allow),
        ]
    );

    app.delete(format!(
        "/connections/{}/grants/notifications.send",
        issued.connection_id
    ))
    .with_cookies_from(&signed_in)
    .await
    .assert_redirect();
    app.delete(format!(
        "/connections/{}/spaces/{}/grants/probe.write",
        issued.connection_id,
        mamasan.get()
    ))
    .with_cookies_from(&signed_in)
    .await
    .assert_redirect();
    let left: Vec<(String, Option<i64>)> = Grant::query()
        .filter(Grant::user_id.eq(owner.id))
        .order_by(Grant::id.asc())
        .get()
        .await?
        .into_iter()
        .map(|grant| (grant.capability, grant.space_id))
        .collect();
    assert_eq!(
        left,
        vec![
            ("notifications.send".to_owned(), Some(mamasan.get())),
            ("probe.write".to_owned(), None),
        ]
    );

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn users_grant_and_remove_space_access_per_capability(app: Application) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("space-grants@example.com").await?;
    let active = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let blocked = support::connection(&owner, Client::ClaudeCode, 30).await?;
    let revoked = support::connection(&owner, Client::Codex, 30).await?;
    app::agents::revoke(owner.id, revoked.connection_id).await?;
    let mamasan = space(&owner, "Mamasan").await?;
    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let grant_url = |connection: i64, capability: &str| {
        format!("/connections/{connection}/spaces/{}/grants/{capability}", mamasan.get())
    };

    for capability in ["probe.write", "probe.read"] {
        app.put(grant_url(active.connection_id, capability))
            .with_cookies_from(&signed_in)
            .json(json!({ "mode": "allow" }))
            .await
            .assert_redirect();
    }
    app.put(grant_url(blocked.connection_id, "probe.read"))
        .with_cookies_from(&signed_in)
        .json(json!({ "mode": "allow" }))
        .await
        .assert_redirect();

    let ended = app
        .put(grant_url(revoked.connection_id, "probe.read"))
        .with_cookies_from(&signed_in)
        .json(json!({ "mode": "allow" }))
        .await;
    ended.assert_unprocessable();
    assert_eq!(
        errors(&ended, "mode"),
        vec!["This connection has ended and its access to Spaces can't change.".to_owned()]
    );
    let ask = app
        .put(grant_url(active.connection_id, "probe.read"))
        .with_cookies_from(&signed_in)
        .json(json!({ "mode": "ask" }))
        .await;
    ask.assert_unprocessable();
    app.put(grant_url(active.connection_id, "probe.unknown"))
        .with_cookies_from(&signed_in)
        .json(json!({ "mode": "allow" }))
        .await
        .assert_not_found();
    app.put(format!(
        "/connections/{}/spaces/{}/grants/probe.read",
        active.connection_id,
        mamasan.get() + 1000
    ))
    .with_cookies_from(&signed_in)
    .json(json!({ "mode": "allow" }))
    .await
    .assert_not_found();

    let access = app
        .get(format!("/connections/{}/spaces", active.connection_id))
        .with_cookies_from(&signed_in)
        .await;
    access.assert_ok();
    assert_eq!(access.header("cache-control"), Some("private, no-store"));
    let access = access.json();
    assert_eq!(access["spaces"], json!([{ "id": mamasan.get(), "name": "Mamasan" }]));
    assert_eq!(
        access["grants"],
        json!([
            { "connectionId": active.connection_id, "spaceId": mamasan.get(), "capability": "probe.write", "mode": "allow" },
            { "connectionId": active.connection_id, "spaceId": mamasan.get(), "capability": "probe.read", "mode": "allow" },
        ])
    );
    assert_eq!(
        access["capabilities"],
        json!([
            { "key": "probe.read", "title": "Read notes", "on": true },
            { "key": "probe.write", "title": "Write notes", "on": true },
        ])
    );
    assert_eq!(access["recent"], json!([]));

    let page = app.get("/spaces").with_cookies_from(&signed_in).await;
    let page = page.assert_inertia();
    assert_eq!(page.prop("grants").and_then(Value::as_array).map(Vec::len), Some(3));

    app.delete(format!(
        "/connections/{}/spaces/{}",
        active.connection_id,
        mamasan.get()
    ))
    .with_cookies_from(&signed_in)
    .await
    .assert_redirect();
    assert_eq!(
        grants::space_permissions(owner.id, active.connection_id).await?,
        Some(Vec::new())
    );
    assert_eq!(
        grants::space_permissions(owner.id, blocked.connection_id)
            .await?
            .map(|grants| grants.len()),
        Some(1)
    );

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn renaming_keeps_access_and_deleting_cascades_but_keeps_inbox_history(app: Application) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("lifecycle@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let mamasan = space(&owner, "Mamasan").await?;
    let kept = space(&owner, "Kept").await?;
    allow(&owner, &issued, probe::WRITE, mamasan).await;
    allow(&owner, &issued, probe::WRITE, kept).await;
    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;

    let written = write(&app, &issued.token, json!({ "space": mamasan.get(), "body": "Before" })).await;
    assert_eq!(structured(&written)["outcome"], "written");
    let entry_id = latest_entry(&owner).await?.id;
    write(&app, &issued.token, json!({ "space": kept.get(), "body": "Elsewhere" })).await;

    app.put(format!("/spaces/{}", mamasan.get()))
        .with_cookies_from(&signed_in)
        .json(json!({ "name": "Mamá San" }))
        .await
        .assert_redirect();
    let renamed = write(&app, &issued.token, json!({ "space": mamasan.get(), "body": "After" })).await;
    assert_eq!(structured(&renamed)["outcome"], "written");
    let after = latest_entry(&owner).await?;
    assert_eq!(after.space_name.as_deref(), Some("Mamá San"));

    let inbox = app.get("/inbox").with_cookies_from(&signed_in).await;
    let inbox = inbox.assert_inertia();
    let rows = inbox.prop("entries").cloned().unwrap_or_default()["data"].clone();
    let row = |id: i64| {
        rows.as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == id).cloned())
            .unwrap_or_default()
    };
    assert_eq!(
        row(entry_id)["space"],
        json!({ "id": mamasan.get(), "name": "Mamá San", "deleted": false })
    );

    app.delete(format!("/spaces/{}", mamasan.get()))
        .with_cookies_from(&signed_in)
        .await
        .assert_redirect_to("/spaces");
    assert!(notes_in(&owner, mamasan).await?.is_empty());
    assert_eq!(notes_in(&owner, kept).await?.len(), 1);
    assert_eq!(Grant::query().filter(Grant::user_id.eq(owner.id)).count().await?, 1);
    let history = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id) & AuditEntry::id.eq(entry_id))
        .first()
        .await?
        .expect("the Inbox keeps the entry");
    assert_eq!(history.space_id, Some(mamasan.get()));
    assert_eq!(history.space_name.as_deref(), Some("Mamasan"));

    let inbox = app.get("/inbox").with_cookies_from(&signed_in).await;
    let inbox = inbox.assert_inertia();
    let rows = inbox.prop("entries").cloned().unwrap_or_default()["data"].clone();
    let deleted_row = rows
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["id"] == entry_id).cloned())
        .unwrap_or_default();
    assert_eq!(
        deleted_row["space"],
        json!({ "id": null, "name": "Mamasan", "deleted": true })
    );
    let detail = app
        .get(format!("/inbox/{}", after.id))
        .with_cookies_from(&signed_in)
        .await;
    let detail = detail.assert_inertia();
    assert_eq!(
        detail.prop("selectedEntry").cloned().unwrap_or_default()["space"],
        json!({ "id": null, "name": "Mamá San", "deleted": true })
    );

    let refused = write(&app, &issued.token, json!({ "space": mamasan.get(), "body": "Gone" })).await;
    assert_eq!(structured(&refused)["reason"], "not_granted");

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn home_counts_spaces_and_those_open_to_active_connections(app: Application) -> laravel::Result<()> {
    let owner = support::user("home-spaces@example.com").await?;
    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let summary = async || {
        let home = app.get("/").with_cookies_from(&signed_in).await;
        home.assert_inertia().prop("spaces").cloned().unwrap_or_default()
    };
    assert_eq!(summary().await, json!({ "total": 0, "open": 0, "paused": true }));

    let active = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let blocked = support::connection(&owner, Client::ClaudeCode, 30).await?;
    let mamasan = space(&owner, "Mamasan").await?;
    let personal = space(&owner, "Personal").await?;
    space(&owner, "Closed").await?;
    allow(&owner, &active, probe::WRITE, mamasan).await;
    allow(&owner, &blocked, probe::READ, personal).await;
    assert_eq!(summary().await, json!({ "total": 3, "open": 0, "paused": true }));

    modules::turn(probe::KEY, Switch::On).await?;
    assert_eq!(summary().await, json!({ "total": 3, "open": 1, "paused": false }));

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn deleting_a_user_deletes_their_spaces_grants_and_space_data(app: Application) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("leaving@example.com").await?;
    let staying = support::user("staying@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let stay_issued = support::connection(&staying, Client::ClaudeAi, 30).await?;
    let mine = space(&owner, "Mine").await?;
    let theirs = space(&staying, "Mine").await?;
    allow(&owner, &issued, probe::WRITE, mine).await;
    allow(&staying, &stay_issued, probe::WRITE, theirs).await;
    write(&app, &issued.token, json!({ "space": mine.get(), "body": "Mine" })).await;
    write(
        &app,
        &stay_issued.token,
        json!({ "space": theirs.get(), "body": "Theirs" }),
    )
    .await;

    app.command_args(["user:delete", "leaving@example.com", "--force"])
        .await
        .assert_successful();

    app.assert_database_missing("spaces", json!({ "user_id": owner.id }))
        .await;
    app.assert_database_missing("grants", json!({ "user_id": owner.id }))
        .await;
    app.assert_database_missing("probe_notes", json!({ "user_id": owner.id }))
        .await;
    app.assert_database_missing("audit_entries", json!({ "user_id": owner.id }))
        .await;
    app.assert_database_count("spaces", 1).await;
    app.assert_database_count("probe_notes", 1).await;
    assert_eq!(notes_in(&staying, theirs).await?.len(), 1);

    Ok(())
}

#[laravel::test(app = race_app)]
async fn space_deletion_serializes_with_the_gate_and_with_grant_changes(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("space-race@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;

    let deleted_first = space(&owner, "Deleted first").await?;
    allow(&owner, &issued, probe::WRITE, deleted_first).await;
    assert!(spaces::delete(owner.id, deleted_first.get()).await?);
    let refused = write(
        &app,
        &issued.token,
        json!({ "space": deleted_first.get(), "body": "x" }),
    )
    .await;
    assert_eq!(structured(&refused)["reason"], "not_granted");
    assert_eq!(
        grants::set(
            owner.id,
            issued.connection_id,
            probe::WRITE,
            GrantScope::Space(deleted_first),
            GrantMode::Allow
        )
        .await?,
        Change::SpaceMissing
    );

    let written_first = space(&owner, "Written first").await?;
    allow(&owner, &issued, probe::WRITE, written_first).await;
    let written = write(
        &app,
        &issued.token,
        json!({ "space": written_first.get(), "body": "x" }),
    )
    .await;
    assert_eq!(structured(&written)["outcome"], "written");
    assert!(spaces::delete(owner.id, written_first.get()).await?);
    assert!(notes_in(&owner, written_first).await?.is_empty());
    app.assert_database_missing("grants", json!({ "space_id": written_first.get() }))
        .await;

    an_admission_waits_for_a_space_delete_and_then_refuses(&app, &owner, &issued).await?;
    a_grant_change_waits_for_a_space_delete_and_then_finds_it_missing(&owner, &issued).await?;
    if db::default_connection()?.driver() == Driver::Postgres {
        a_space_delete_waits_for_an_admission_holding_its_grant(&owner, &issued).await?;
        a_space_delete_waits_for_a_grant_change_and_then_removes_its_grant(&owner, &issued).await?;
    }

    Ok(())
}

async fn a_space_delete_waits_for_an_admission_holding_its_grant(owner: &User, issued: &Issued) -> laravel::Result<()> {
    let held_space = space(owner, "Held by the gate").await?;
    allow(owner, issued, probe::WRITE, held_space).await;
    let id = held_space.get();

    let mut admission = db::begin().await?;
    let held: Vec<String> = db::query!(admission, "SELECT mode FROM grants WHERE space_id = {id} FOR SHARE")
        .select_as()
        .await?;
    assert_eq!(held, vec!["allow"]);

    let owner_id = owner.id;
    let deleting = laravel::task::spawn(async move { spaces::delete(owner_id, id).await });
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(
        !deleting.is_finished(),
        "deleting a Space waits for an admission holding its grant"
    );

    admission.commit().await?;
    assert!(deleting.await.expect("the delete finished")?);

    Ok(())
}

async fn an_admission_waits_for_a_space_delete_and_then_refuses(
    app: &Application,
    owner: &User,
    issued: &Issued,
) -> laravel::Result<()> {
    let doomed = space(owner, "Deleted mid-call").await?;
    allow(owner, issued, probe::WRITE, doomed).await;
    let id = doomed.get();

    let mut deleting = db::begin().await?;
    db::query!(deleting, "DELETE FROM spaces WHERE id = {id}")
        .update()
        .await?;

    let (racing_app, token) = (app.clone(), issued.token.clone());
    let call = laravel::task::spawn(async move {
        write(&racing_app, &token, json!({ "space": id, "body": "Raced the delete" })).await
    });
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!call.is_finished(), "an admission waits for a Space delete to commit");

    deleting.commit().await?;
    let response = call.await.expect("the call finished");
    assert_eq!(structured(&response)["reason"], "not_granted");
    let entry = latest_entry(owner).await?;
    assert_eq!(entry.space_id, None);
    assert!(notes_in(owner, doomed).await?.is_empty());

    Ok(())
}

async fn a_grant_change_waits_for_a_space_delete_and_then_finds_it_missing(
    owner: &User,
    issued: &Issued,
) -> laravel::Result<()> {
    let doomed = space(owner, "Deleted during a grant").await?;
    let id = doomed.get();

    let mut deleting = db::begin().await?;
    db::query!(deleting, "DELETE FROM spaces WHERE id = {id}")
        .update()
        .await?;

    let (owner_id, connection_id) = (owner.id, issued.connection_id);
    let granting = laravel::task::spawn(async move {
        grants::set(
            owner_id,
            connection_id,
            probe::WRITE,
            GrantScope::Space(doomed),
            GrantMode::Allow,
        )
        .await
    });
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(
        !granting.is_finished(),
        "a grant change waits for a Space delete to commit"
    );

    deleting.commit().await?;
    assert_eq!(granting.await.expect("the grant finished")?, Change::SpaceMissing);

    Ok(())
}

async fn a_space_delete_waits_for_a_grant_change_and_then_removes_its_grant(
    owner: &User,
    issued: &Issued,
) -> laravel::Result<()> {
    let target = space(owner, "Granted during a delete").await?;
    let id = target.get();
    let (owner_id, connection_id) = (owner.id, issued.connection_id);

    let mut granting = db::begin().await?;
    let locked: Vec<i64> = db::query!(granting, "SELECT id FROM spaces WHERE id = {id} FOR SHARE")
        .select_as()
        .await?;
    assert_eq!(locked, vec![id]);
    let now = laravel::now().timestamp();
    db::query!(
        granting,
        "INSERT INTO grants (user_id, connection_id, capability, mode, space_id, created_at, updated_at) VALUES ({owner_id}, {connection_id}, 'probe.write', 'allow', {id}, {now}, {now})"
    )
    .insert()
    .await?;

    let deleting = laravel::task::spawn(async move { spaces::delete(owner_id, id).await });
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(
        !deleting.is_finished(),
        "deleting a Space waits for a grant change holding it"
    );

    granting.commit().await?;
    assert!(deleting.await.expect("the delete finished")?);
    assert_eq!(Grant::query().filter(Grant::space_id.eq(id)).count().await?, 0);

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn paused_modules_refuse_web_space_grant_changes_and_clear_space_ignores_wrong_scope(
    app: Application,
) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("paused-and-scope@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let target = space(&owner, "Mamasan").await?;
    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let now = laravel::now().timestamp();

    grants::set(
        owner.id,
        issued.connection_id,
        notifications::SEND,
        GrantScope::Installation,
        GrantMode::Allow,
    )
    .await?;
    allow(&owner, &issued, probe::READ, target).await;
    db::table("grants")
        .insert(laravel::db::values! {
            user_id: owner.id,
            connection_id: issued.connection_id,
            capability: notifications::SEND.as_str(),
            mode: GrantMode::Allow,
            space_id: target.get(),
            created_at: now,
            updated_at: now,
        })
        .await?;

    let cleared = grants::clear_space(owner.id, issued.connection_id, target).await?;
    assert_eq!(cleared, Change::Applied);
    app.assert_database_missing(
        "grants",
        json!({
            "user_id": owner.id,
            "connection_id": issued.connection_id,
            "capability": probe::READ.as_str(),
            "space_id": target.get(),
        }),
    )
    .await;
    app.assert_database_has(
        "grants",
        json!({
            "user_id": owner.id,
            "connection_id": issued.connection_id,
            "capability": notifications::SEND.as_str(),
            "space_id": target.get(),
        }),
    )
    .await;
    assert_eq!(
        grants::notifications_allowed_by_connection(owner.id)
            .await?
            .get(&issued.connection_id),
        Some(&true)
    );

    modules::turn(probe::KEY, Switch::Off).await?;
    let put_paused = app
        .put(format!(
            "/connections/{}/spaces/{}/grants/probe.read",
            issued.connection_id,
            target.get()
        ))
        .with_cookies_from(&signed_in)
        .json(json!({ "mode": "allow" }))
        .await;
    assert_eq!(put_paused.status(), 409);

    let delete_paused = app
        .delete(format!(
            "/connections/{}/spaces/{}/grants/probe.read",
            issued.connection_id,
            target.get()
        ))
        .with_cookies_from(&signed_in)
        .await;
    delete_paused.assert_redirect();

    Ok(())
}

#[laravel::test]
async fn concurrent_renames_to_the_same_name_never_return_server_error(app: Application) -> laravel::Result<()> {
    let owner = support::user("rename-race@example.com").await?;
    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let first = space(&owner, "First").await?;
    let second = space(&owner, "Second").await?;

    for round in 0..8 {
        let target = format!("Shared {round}");
        let url_a = format!("/spaces/{}", first.get());
        let url_b = format!("/spaces/{}", second.get());
        let (a, b) = tokio::join!(
            app.put(&url_a)
                .with_cookies_from(&signed_in)
                .json(json!({ "name": target })),
            app.put(&url_b)
                .with_cookies_from(&signed_in)
                .json(json!({ "name": target })),
        );
        let mut statuses = [a.status().as_u16(), b.status().as_u16()];
        statuses.sort_unstable();
        assert_eq!(statuses, [302, 422]);
    }

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn optional_space_reads_keep_every_allowed_even_with_one_space_and_list_spaces_includes_ask_tools(
    app: Application,
) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("admitted-target@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let solo = space(&owner, "Solo").await?;
    let ask_space = space(&owner, "Guarded").await?;
    allow(&owner, &issued, probe::READ, solo).await;

    let now = laravel::now().timestamp();
    db::table("grants")
        .insert(values! {
            user_id: owner.id,
            connection_id: issued.connection_id,
            capability: probe::WRITE.as_str(),
            mode: "ask",
            space_id: ask_space.get(),
            created_at: now,
            updated_at: now,
        })
        .await?;

    let listed = list_spaces(&app, &issued.token).await;
    assert_eq!(listed["result"]["isError"], false);
    assert_eq!(
        structured(&listed)["spaces"],
        json!([
            {
                "id": ask_space.get(),
                "name": "Guarded",
                "capabilities": ["probe.write"],
                "tools": [probe::TOOL, probe::DELETE_TOOL]
            },
            {
                "id": solo.get(),
                "name": "Solo",
                "capabilities": ["probe.read"],
                "tools": [probe::READ_TOOL, probe::COUNT_TOOL]
            },
        ])
    );

    let (_, omitted) = support::call_tool(&app, &issued.token, probe::COUNT_TOOL, json!({})).await;
    assert_eq!(omitted["result"]["isError"], false);
    assert_eq!(structured(&omitted)["target"], "every_allowed");
    assert_eq!(structured(&omitted)["explicit_space"], Value::Null);
    assert_eq!(structured(&omitted)["connection_id"], issued.connection_id);
    assert_eq!(latest_entry(&owner).await?.tool.as_deref(), Some(probe::COUNT_TOOL));

    let (_, named) = support::call_tool(&app, &issued.token, probe::COUNT_TOOL, json!({ "space": solo.get() })).await;
    assert_eq!(named["result"]["isError"], false);
    assert_eq!(structured(&named)["target"], "one");
    assert_eq!(structured(&named)["explicit_space"], solo.get());
    assert_eq!(structured(&named)["connection_id"], issued.connection_id);

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn multi_tool_grants_attribute_each_tool_and_generic_failures_in_audit_and_inbox(
    app: Application,
) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("tool-audit@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let personal = space(&owner, "Personal").await?;
    allow(&owner, &issued, probe::WRITE, personal).await;

    let (_, created) = support::call_tool(
        &app,
        &issued.token,
        probe::TOOL,
        json!({ "space": personal.get(), "body": "Fresh note" }),
    )
    .await;
    let note_id = structured(&created)["note"].as_i64().expect("created note id");
    let write_entry = latest_entry(&owner).await?;
    assert_eq!(write_entry.capability.as_deref(), Some("probe.write"));
    assert_eq!(write_entry.tool.as_deref(), Some(probe::TOOL));
    assert_eq!(write_entry.outcome, Some(Outcome::Succeeded));

    let (_, invalid) = support::call_tool(
        &app,
        &issued.token,
        probe::DELETE_TOOL,
        json!({ "space": personal.get(), "id": 0 }),
    )
    .await;
    assert_eq!(structured(&invalid)["reason"], "invalid_input");
    let invalid_entry = latest_entry(&owner).await?;
    assert_eq!(invalid_entry.tool.as_deref(), Some(probe::DELETE_TOOL));
    assert_eq!(invalid_entry.reason, Some(Reason::InvalidInput));

    let (_, missing) = support::call_tool(
        &app,
        &issued.token,
        probe::DELETE_TOOL,
        json!({ "space": personal.get(), "id": note_id + 999 }),
    )
    .await;
    assert_eq!(missing["result"]["isError"], true);
    assert_eq!(structured(&missing)["outcome"], "not_deleted");
    assert_eq!(structured(&missing)["reason"], "not_found");
    let missing_entry = latest_entry(&owner).await?;
    assert_eq!(missing_entry.tool.as_deref(), Some(probe::DELETE_TOOL));
    assert_eq!(missing_entry.outcome, Some(Outcome::Failed));
    assert_eq!(missing_entry.reason, Some(Reason::NotFound));

    let (_, conflict) = support::call_tool(
        &app,
        &issued.token,
        probe::DELETE_TOOL,
        json!({ "space": personal.get(), "id": note_id, "expected_version": 2 }),
    )
    .await;
    assert_eq!(conflict["result"]["isError"], true);
    assert_eq!(structured(&conflict)["outcome"], "not_deleted");
    assert_eq!(structured(&conflict)["reason"], "version_conflict");
    assert!(structured(&conflict).get("current_version").is_none());
    let conflict_entry = latest_entry(&owner).await?;
    assert_eq!(conflict_entry.tool.as_deref(), Some(probe::DELETE_TOOL));
    assert_eq!(conflict_entry.outcome, Some(Outcome::Failed));
    assert_eq!(conflict_entry.reason, Some(Reason::VersionConflict));

    let (_, deleted) = support::call_tool(
        &app,
        &issued.token,
        probe::DELETE_TOOL,
        json!({ "space": personal.get(), "id": note_id, "expected_version": 1 }),
    )
    .await;
    assert_eq!(deleted["result"]["isError"], false);
    assert_eq!(structured(&deleted)["outcome"], "deleted");
    let delete_entry = latest_entry(&owner).await?;
    assert_eq!(delete_entry.tool.as_deref(), Some(probe::DELETE_TOOL));
    assert_eq!(delete_entry.outcome, Some(Outcome::Succeeded));

    let now = laravel::now().timestamp();
    let reused_name_entry = db::table("audit_entries")
        .insert_get_id(
            values! {
                user_id: owner.id,
                inbox_position: app::inbox::next_position(owner.id).await?,
                connection_id: issued.connection_id,
                capability: "retired.write",
                tool: probe::TOOL,
                outcome: "succeeded",
                started_at: now,
                finished_at: now,
            },
            "id",
        )
        .await?;

    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let inbox = app.get("/inbox").with_cookies_from(&signed_in).await;
    let entries = inbox.assert_inertia().prop("entries").cloned().unwrap_or_default();
    let find = |id: i64| {
        entries["data"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == id).cloned())
            .expect("entry in inbox")
    };
    assert_eq!(find(write_entry.id)["tool"], probe::TOOL);
    assert_eq!(find(write_entry.id)["toolTitle"], "Write a probe note");
    assert_eq!(find(delete_entry.id)["tool"], probe::DELETE_TOOL);
    assert_eq!(find(delete_entry.id)["toolTitle"], "Delete a probe note");
    assert_eq!(find(missing_entry.id)["reason"], "not_found");
    assert_eq!(find(conflict_entry.id)["reason"], "version_conflict");
    assert_eq!(find(reused_name_entry)["tool"], probe::TOOL);
    assert_eq!(find(reused_name_entry)["toolTitle"], Value::Null);

    app::agents::revoke(owner.id, issued.connection_id).await?;
    let (status, _) = support::call_tool(&app, &issued.token, probe::TOOL, json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let auth_refusal = latest_entry(&owner).await?;
    assert_eq!(auth_refusal.capability, None);
    assert_eq!(auth_refusal.tool, None);
    assert_eq!(auth_refusal.reason, Some(Reason::ConnectionRevoked));

    Ok(())
}
