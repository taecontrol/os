mod support;

use std::fs;
use std::path::Path;
use std::time::Duration;

use app::capabilities::Capability;
use app::clients::Client;
use app::connections::Issued;
use app::gate::{self, Admission, Attempt, Availability, Claims, EntryId, Finished, Refusal};
use app::grants::{self, Change, GrantScope};
use app::mcp::{self, ToolCall};
use app::models::{AgentToken, AuditEntry, Grant, GrantMode, Liveness, Outcome, Reason, User};
use app::modules::{self, Module, Switch, Turned};
use app::notifications;
use app::spaces::{self, Saved, SpaceId, SpaceName};
use laravel::db::{self, Driver, values};
use laravel::testing::prelude::*;
use rmcp::model::{CallToolResult, JsonObject, Tool};
use serde_json::{Value, json};
use support::probe::{self, ProbeNote, SweepNotes, WriteNote};
use support::{latest_entry, structured};

fn shipped_but_not_installed() -> Application {
    app::testing::configure_shipping(vec![probe::module()])
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .create()
}

fn race_app() -> Application {
    support::race_app("modules")
}

async fn work(owner_id: i64) -> laravel::Result<SpaceId> {
    let name = SpaceName::parse("Work").expect("Work is a valid Space name");
    match spaces::create(owner_id, &name).await? {
        Saved::Saved(space) => Ok(SpaceId::new(space.id)),
        Saved::Duplicate(_) | Saved::Missing => {
            let listed = spaces::list(owner_id).await?;
            let space = listed.into_iter().find(|space| space.name == "Work");
            Ok(SpaceId::new(space.expect("the Work Space exists").id))
        }
    }
}

async fn granted(owner: &User, client: Client) -> laravel::Result<Issued> {
    let issued = support::connection(owner, client, 30).await?;
    let space = work(owner.id).await?;
    assert_eq!(
        grants::set(
            owner.id,
            issued.connection_id,
            probe::WRITE,
            GrantScope::Space(space),
            GrantMode::Allow
        )
        .await?,
        Change::Applied
    );
    Ok(issued)
}

async fn write(app: &Application, token: &str, body: &str) -> (StatusCode, Value) {
    let owner = AgentToken::query()
        .filter(AgentToken::hash.eq(app::connections::fingerprint(token)))
        .value(AgentToken::user_id)
        .await
        .ok()
        .flatten()
        .expect("the token belongs to a connection");
    let space = work(owner).await.expect("the Work Space exists");
    write_in(app, token, space, body).await
}

async fn write_in(app: &Application, token: &str, space: SpaceId, body: &str) -> (StatusCode, Value) {
    support::call_tool(app, token, probe::TOOL, json!({ "body": body, "space": space.get() })).await
}

async fn entry_count(owner: &User) -> laravel::Result<u64> {
    AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .count()
        .await
}

async fn notes_of(owner: &User) -> laravel::Result<Vec<ProbeNote>> {
    ProbeNote::query()
        .filter(ProbeNote::user_id.eq(owner.id))
        .order_by(ProbeNote::id.asc())
        .get()
        .await
}

async fn probe_grant(owner: &User, connection_id: i64) -> laravel::Result<Option<GrantMode>> {
    Grant::query()
        .filter(
            Grant::user_id.eq(owner.id)
                & Grant::connection_id.eq(connection_id)
                & Grant::capability.eq(probe::WRITE.as_str()),
        )
        .value(Grant::mode)
        .await
}

async fn boot_error(builder: laravel::foundation::ApplicationBuilder) -> String {
    let error = builder.create().boot().await.expect_err("booting fails");
    format!("{error:#}")
}

#[laravel::test(app = support::with_agents)]
async fn the_shipped_binary_installs_no_modules_and_refuses_unknown_or_core_names(
    app: Application,
) -> laravel::Result<()> {
    app.command("module:list")
        .await
        .assert_successful()
        .assert_output_contains("No modules are installed on this OS.");

    app.command("module:on probe")
        .await
        .assert_failed()
        .assert_error_output_contains("No installed module is named `probe`. No modules are installed on this OS.");

    app.command("module:off notifications")
        .await
        .assert_failed()
        .assert_error_output_contains("`notifications` is part of OS's Core, which is always on.");

    app.assert_database_empty("modules").await;

    Ok(())
}

#[laravel::test]
async fn modules_this_os_cannot_install_stop_it_from_booting() {
    let unknown = boot_error(app::testing::configure().with_env("MODULES", "probe")).await;
    assert!(
        unknown.contains("MODULES names `probe`, which this OS doesn't ship; shipped modules: notes"),
        "{unknown}"
    );

    let ghost =
        boot_error(app::testing::configure_shipping(vec![probe::module()]).with_env("MODULES", "probe, ghost")).await;
    assert!(
        ghost.contains("MODULES names `ghost`, which this OS doesn't ship; shipped modules: probe"),
        "{ghost}"
    );

    let twice = boot_error(app::testing::configure_shipping(vec![probe::module(), probe::module()])).await;
    assert!(twice.contains("module `probe` is shipped more than once"), "{twice}");

    let impostor = Module::new("notifications", "Impostor").capability(
        Capability::installation("notifications.spoof", "Spoof notifications", &[GrantMode::Allow]).tool::<WriteNote>(),
    );
    let core = boot_error(app::testing::configure_shipping(vec![impostor]).with_env("MODULES", "notifications")).await;
    assert!(
        core.contains("module `notifications` uses a name that belongs to Core"),
        "{core}"
    );

    let borrowed = Module::new("other", "Other").capability(
        Capability::installation("probe.write", "Write probe notes", &[GrantMode::Allow]).tool::<WriteNote>(),
    );
    let prefix = boot_error(app::testing::configure_shipping(vec![borrowed]).with_env("MODULES", "other")).await;
    assert!(
        prefix.contains("capability `probe.write` of module `other` must start with `other.`"),
        "{prefix}"
    );

    let copycat = Module::new("copycat", "Copycat").capability(
        Capability::installation("copycat.write", "Write copycat notes", &[GrantMode::Allow]).tool::<WriteNote>(),
    );
    let clash = boot_error(
        app::testing::configure_shipping(vec![probe::module(), copycat]).with_env("MODULES", "probe,copycat"),
    )
    .await;
    assert!(
        clash.contains("tool `write_probe_note` is declared more than once"),
        "{clash}"
    );

    let hollow = Module::new("hollow", "Hollow").capability(Capability::in_spaces(
        "hollow.read",
        "Read nothing",
        &[GrantMode::Allow],
    ));
    let no_tools = boot_error(app::testing::configure_shipping(vec![hollow]).with_env("MODULES", "hollow")).await;
    assert!(
        no_tools.contains("capability `hollow.read` declares no tools"),
        "{no_tools}"
    );

    let malformed = boot_error(app::testing::configure_shipping(vec![Module::new("Bad-Name", "Bad")])).await;
    assert!(
        malformed.contains("module `Bad-Name` must be named with lowercase letters"),
        "{malformed}"
    );

    struct NonAsciiTool;
    impl Attempt for NonAsciiTool {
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
    impl ToolCall for NonAsciiTool {
        const NAME: &'static str = "café";
        const TITLE: &'static str = "Cafe";
        const ACTION: &'static str = "run cafe";
        const NOTHING_DONE: &'static str = "Nothing happened.";
        fn describe() -> Tool {
            Tool::new(Self::NAME, "Cafe.", mcp::json_object(json!({ "type": "object" })))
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

    struct OverlongTool;
    impl Attempt for OverlongTool {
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
    impl ToolCall for OverlongTool {
        const NAME: &'static str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        const TITLE: &'static str = "Overlong";
        const ACTION: &'static str = "run overlong";
        const NOTHING_DONE: &'static str = "Nothing happened.";
        fn describe() -> Tool {
            Tool::new(Self::NAME, "Overlong.", mcp::json_object(json!({ "type": "object" })))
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

    let non_ascii = Module::new("unicode", "Unicode")
        .capability(Capability::installation("unicode.run", "Run unicode", &[GrantMode::Allow]).tool::<NonAsciiTool>());
    let non_ascii_error =
        boot_error(app::testing::configure_shipping(vec![non_ascii]).with_env("MODULES", "unicode")).await;
    assert!(
        non_ascii_error.contains(
            "tool `café` of capability `unicode.run` must be 1 to 64 ASCII letters, digits, underscores, hyphens, or dots"
        ),
        "{non_ascii_error}"
    );

    let overlong = Module::new("longname", "Longname").capability(
        Capability::installation("longname.run", "Run overlong", &[GrantMode::Allow]).tool::<OverlongTool>(),
    );
    let overlong_error =
        boot_error(app::testing::configure_shipping(vec![overlong]).with_env("MODULES", "longname")).await;
    assert!(
        overlong_error.contains("must be 1 to 64 ASCII letters, digits, underscores, hyphens, or dots"),
        "{overlong_error}"
    );
}

#[laravel::test(app = support::with_probe)]
async fn an_installed_module_starts_off_until_the_operator_turns_it_on(app: Application) -> laravel::Result<()> {
    let owner = support::user("starts-off@example.com").await?;
    let issued = granted(&owner, Client::ClaudeAi).await?;
    grants::set(
        owner.id,
        issued.connection_id,
        notifications::SEND,
        GrantScope::Installation,
        GrantMode::Allow,
    )
    .await?;

    app.command("module:list")
        .await
        .assert_successful()
        .assert_output_contains("probe")
        .assert_output_contains("Probe")
        .assert_output_contains("off")
        .assert_output_contains("never turned on");
    app.assert_database_empty("modules").await;
    assert!(!modules::is_on(probe::KEY).await);

    assert_eq!(
        support::tool_names(&app, &issued.token).await,
        vec!["send_notification", "list_agents"]
    );

    let (status, refused) = write(&app, &issued.token, "Too early").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(refused["result"]["isError"], true);
    assert_eq!(structured(&refused)["outcome"], "refused");
    assert_eq!(structured(&refused)["reason"], "module_off");

    let entry = latest_entry(&owner).await?;
    assert_eq!(entry.capability.as_deref(), Some("probe.write"));
    assert_eq!(entry.outcome, Some(Outcome::Refused));
    assert_eq!(entry.reason, Some(Reason::ModuleOff));
    assert!(notes_of(&owner).await?.is_empty());

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn a_granted_connection_sees_and_runs_the_tool_once_the_module_is_on(app: Application) -> laravel::Result<()> {
    app.command("module:on probe")
        .await
        .assert_successful()
        .assert_error_output_contains("Probe is on. Agents with a grant can use it from now on.");

    let owner = support::user("turned-on@example.com").await?;
    let ungranted = support::connection(&owner, Client::Codex, 30).await?;
    let issued = granted(&owner, Client::ClaudeAi).await?;

    assert!(support::tool_names(&app, &ungranted.token).await.is_empty());
    assert_eq!(
        support::tool_names(&app, &issued.token).await,
        vec!["list_spaces", "list_agents", probe::TOOL, probe::DELETE_TOOL]
    );

    let (status, written) = write(&app, &issued.token, "Hello from the probe").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(written["result"]["isError"], false);
    assert_eq!(structured(&written)["outcome"], "written");

    let entry = latest_entry(&owner).await?;
    assert_eq!(entry.capability.as_deref(), Some("probe.write"));
    assert_eq!(entry.tool.as_deref(), Some(probe::TOOL));
    assert_eq!(entry.outcome, Some(Outcome::Succeeded));
    let notes = notes_of(&owner).await?;
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].body, "Hello from the probe");
    assert_eq!(structured(&written)["note"], notes[0].id);

    let listed = app.command("module:list").await;
    listed
        .assert_successful()
        .assert_output_contains("on")
        .assert_output_missing("never turned on");
    app.command("probe:count")
        .await
        .assert_successful()
        .assert_output_contains("1 probe notes");
    app.command("schedule:list")
        .await
        .assert_successful()
        .assert_output_contains("SweepNotes");

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn turning_a_module_off_refuses_agents_and_writes_but_keeps_grants_reads_and_core(
    app: Application,
) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("turned-off@example.com").await?;
    let issued = granted(&owner, Client::ClaudeAi).await?;
    grants::set(
        owner.id,
        issued.connection_id,
        notifications::SEND,
        GrantScope::Installation,
        GrantMode::Allow,
    )
    .await?;
    let (_, written) = write(&app, &issued.token, "Written before off").await;
    assert_eq!(structured(&written)["outcome"], "written");
    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;

    app.command("module:off probe")
        .await
        .assert_successful()
        .assert_error_output_contains(
            "Probe is off. Agents are refused from now on. User grants and stored data are kept.",
        )
        .assert_error_output_missing("still running");

    assert_eq!(
        support::tool_names(&app, &issued.token).await,
        vec!["send_notification", "list_agents"]
    );

    let (status, refused) = write(&app, &issued.token, "Written after off").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(structured(&refused)["reason"], "module_off");
    let text = refused["result"]["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        text.contains("has turned this off for now. Nothing was written."),
        "{text}"
    );
    let refused_entry = latest_entry(&owner).await?;
    assert_eq!(refused_entry.capability.as_deref(), Some("probe.write"));
    assert_eq!(refused_entry.tool.as_deref(), Some(probe::TOOL));
    assert_eq!(refused_entry.reason, Some(Reason::ModuleOff));

    let blocked_write = app
        .post("/probe/notes")
        .with_cookies_from(&signed_in)
        .json(json!({ "body": "Typed while off", "space": work(owner.id).await?.get() }))
        .await;
    assert_eq!(blocked_write.status(), StatusCode::CONFLICT);

    app.job(SweepNotes).await.assert_deleted();

    let notes = notes_of(&owner).await?;
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].body, "Written before off");
    assert!(!notes[0].swept);
    assert_eq!(probe_grant(&owner, issued.connection_id).await?, Some(GrantMode::Allow));

    let read = app.get("/probe/notes").with_cookies_from(&signed_in).await;
    read.assert_ok();
    let read = read.json();
    assert_eq!(read["on"], false);
    assert_eq!(read["notes"][0]["body"], "Written before off");

    let misplaced = app.delete("/probe/notes").with_cookies_from(&signed_in).await;
    assert_eq!(misplaced.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(notes_of(&owner).await?.len(), 1);

    let (_, notified) = support::call_tool(
        &app,
        &issued.token,
        "send_notification",
        json!({ "message": "Core keeps working" }),
    )
    .await;
    assert_eq!(structured(&notified)["outcome"], "not_sent");
    assert_eq!(structured(&notified)["reason"], "not_configured");
    let core_entry = latest_entry(&owner).await?;
    assert_eq!(core_entry.capability.as_deref(), Some("notifications.send"));
    assert_eq!(core_entry.outcome, Some(Outcome::Failed));

    let inbox = app.get("/inbox").with_cookies_from(&signed_in).await;
    let page = inbox.assert_inertia();
    let entries = page.prop("entries").cloned().unwrap_or_default();
    let shown = entries["data"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["id"] == refused_entry.id).cloned())
        .expect("the refused attempt is in the Inbox");
    assert_eq!(shown["reason"], "module_off");
    assert_eq!(shown["status"], "refused");
    assert_eq!(shown["capability"], "probe.write");
    assert_eq!(shown["capabilityTitle"], "Write notes");
    assert_eq!(shown["tool"], probe::TOOL);
    assert_eq!(shown["toolTitle"], "Write a probe note");

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn turning_a_module_back_on_restores_suspended_grants_but_not_removed_ones(
    app: Application,
) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("turned-back-on@example.com").await?;
    let kept = granted(&owner, Client::ClaudeAi).await?;
    let removed = granted(&owner, Client::Codex).await?;
    app.command("module:off probe").await.assert_successful();

    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let space = work(owner.id).await?;
    app.delete(format!("/connections/{}/grants/probe.write", removed.connection_id))
        .with_cookies_from(&signed_in)
        .await
        .assert_not_found();
    app.delete(format!(
        "/connections/{}/spaces/{space}/grants/probe.write",
        removed.connection_id
    ))
    .with_cookies_from(&signed_in)
    .await
    .assert_redirect();
    assert_eq!(probe_grant(&owner, removed.connection_id).await?, None);
    assert_eq!(probe_grant(&owner, kept.connection_id).await?, Some(GrantMode::Allow));

    app.command("module:on probe")
        .await
        .assert_successful()
        .assert_error_output_contains("Probe is on.");

    assert_eq!(
        support::tool_names(&app, &kept.token).await,
        vec!["list_spaces", "list_agents", probe::TOOL, probe::DELETE_TOOL]
    );
    let (_, written) = write(&app, &kept.token, "Back again").await;
    assert_eq!(structured(&written)["outcome"], "written");

    assert!(support::tool_names(&app, &removed.token).await.is_empty());
    let (_, refused) = write(&app, &removed.token, "Still removed").await;
    assert_eq!(structured(&refused)["reason"], "not_granted");
    assert_eq!(notes_of(&owner).await?.len(), 1);

    Ok(())
}

#[test]
fn the_gate_decides_liveness_then_grant_then_module_then_approval() {
    let modes = [
        None,
        Some(GrantMode::Allow),
        Some(GrantMode::Ask),
        Some(GrantMode::Deny),
    ];
    let availabilities = [
        Availability::Core,
        Availability::Module(Switch::On),
        Availability::Module(Switch::Off),
    ];

    for (liveness, refusal) in [
        (Liveness::Revoked, Refusal::ConnectionRevoked),
        (Liveness::Ended, Refusal::ConnectionExpired),
        (Liveness::Blocked, Refusal::ClientBlocked),
    ] {
        for mode in modes {
            for availability in availabilities {
                assert_eq!(gate::decide(liveness, mode, availability), Some(refusal));
            }
        }
    }

    for availability in availabilities {
        assert_eq!(
            gate::decide(Liveness::Active, None, availability),
            Some(Refusal::NotGranted)
        );
        assert_eq!(
            gate::decide(Liveness::Active, Some(GrantMode::Deny), availability),
            Some(Refusal::DeniedByGrant)
        );
    }

    let off = Availability::Module(Switch::Off);
    assert_eq!(
        gate::decide(Liveness::Active, Some(GrantMode::Allow), off),
        Some(Refusal::ModuleOff)
    );
    assert_eq!(
        gate::decide(Liveness::Active, Some(GrantMode::Ask), off),
        Some(Refusal::ModuleOff)
    );

    for available in [Availability::Core, Availability::Module(Switch::On)] {
        assert_eq!(
            gate::decide(Liveness::Active, Some(GrantMode::Ask), available),
            Some(Refusal::ApprovalUnavailable)
        );
        assert_eq!(gate::decide(Liveness::Active, Some(GrantMode::Allow), available), None);
    }
}

#[laravel::test(app = support::with_probe)]
async fn refusals_follow_the_agreed_precedence_over_module_state(app: Application) -> laravel::Result<()> {
    let owner = support::user("precedence@example.com").await?;
    let ungranted = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let denied = granted(&owner, Client::ClaudeAi).await?;
    let asking = granted(&owner, Client::ClaudeAi).await?;
    let allowed = granted(&owner, Client::Codex).await?;
    let (denied_id, asking_id) = (denied.connection_id, asking.connection_id);
    db::query!("UPDATE grants SET mode = 'deny' WHERE connection_id = {denied_id}")
        .update()
        .await?;
    db::query!("UPDATE grants SET mode = 'ask' WHERE connection_id = {asking_id}")
        .update()
        .await?;

    let reason = async |token: &str, body: &str| {
        let (_, response) = write(&app, token, body).await;
        structured(&response)["reason"].clone()
    };

    assert_eq!(reason(&ungranted.token, "x").await, "not_granted");
    assert_eq!(reason(&ungranted.token, " ").await, "not_granted");
    assert_eq!(reason(&denied.token, "x").await, "denied_by_grant");
    assert_eq!(reason(&asking.token, "x").await, "module_off");
    assert_eq!(reason(&allowed.token, " ").await, "module_off");
    assert_eq!(latest_entry(&owner).await?.reason, Some(Reason::ModuleOff));

    modules::turn(probe::KEY, Switch::On).await?;
    assert_eq!(reason(&denied.token, "x").await, "denied_by_grant");
    assert_eq!(reason(&asking.token, "x").await, "approval_unavailable");
    assert_eq!(reason(&allowed.token, " ").await, "invalid_input");
    let invalid = latest_entry(&owner).await?;
    assert_eq!(invalid.outcome, Some(Outcome::Failed));
    assert_eq!(invalid.reason, Some(Reason::InvalidInput));
    assert!(notes_of(&owner).await?.is_empty());

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn an_unreadable_modules_table_fails_every_module_surface_closed(app: Application) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("unreadable@example.com").await?;
    let issued = granted(&owner, Client::ClaudeAi).await?;
    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let before = entry_count(&owner).await?;

    db::query!("DROP TABLE modules").statement().await?;

    let (status, response) = write(&app, &issued.token, "Must not run").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response["error"]["code"], -32603);
    assert!(response["result"].is_null());
    assert_eq!(entry_count(&owner).await?, before);
    assert!(notes_of(&owner).await?.is_empty());

    let (_, listed) = support::rpc(
        &app,
        &issued.token,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await;
    assert_eq!(listed["error"]["code"], -32603);

    let blocked = app
        .post("/probe/notes")
        .with_cookies_from(&signed_in)
        .json(json!({ "body": "Must not save", "space": work(owner.id).await?.get() }))
        .await;
    assert_eq!(blocked.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(notes_of(&owner).await?.is_empty());

    app.job(SweepNotes).await.assert_deleted();

    app.command("module:list")
        .await
        .assert_failed()
        .assert_error_output_contains("OS couldn't reach its database or waited too long for it, so nothing changed.");
    app.command("module:on probe").await.assert_failed();

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn repeating_on_or_off_succeeds_without_changing_anything(app: Application) -> laravel::Result<()> {
    app.command("module:off probe")
        .await
        .assert_successful()
        .assert_error_output_contains("Probe is already off.");
    app.assert_database_empty("modules").await;

    app.command("module:on probe").await.assert_successful();
    app.command("module:on probe")
        .await
        .assert_successful()
        .assert_error_output_contains("Probe is already on.");
    app.assert_database_count("modules", 1).await;
    app.assert_database_has("modules", json!({ "key": "probe", "enabled": true }))
        .await;

    assert_eq!(modules::turn(probe::KEY, Switch::Off).await?, Turned::Changed);
    assert_eq!(modules::turn(probe::KEY, Switch::Off).await?, Turned::Already);
    app.command("module:off probe")
        .await
        .assert_successful()
        .assert_error_output_contains("Probe is already off.");
    app.assert_database_count("modules", 1).await;
    app.assert_database_has("modules", json!({ "key": "probe", "enabled": false }))
        .await;

    app.command("module:on ghost")
        .await
        .assert_failed()
        .assert_error_output_contains("No installed module is named `ghost`. Installed: probe.");
    app.command("module:off notifications")
        .await
        .assert_failed()
        .assert_error_output_contains("`notifications` is part of OS's Core");

    Ok(())
}

#[laravel::test(app = support::with_probe)]
async fn turning_off_reports_actions_that_are_still_running(app: Application) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let owner = support::user("still-running@example.com").await?;
    let issued = granted(&owner, Client::ClaudeAi).await?;
    db::table("audit_entries")
        .insert(values! {
            user_id: owner.id,
            inbox_position: app::inbox::next_position(owner.id).await?,
            connection_id: issued.connection_id,
            capability: "probe.write",
            started_at: laravel::now().timestamp(),
        })
        .await?;

    app.command("module:off probe")
        .await
        .assert_successful()
        .assert_error_output_contains("1 Probe action that started before this is still running.");

    Ok(())
}

#[laravel::test(app = shipped_but_not_installed)]
async fn a_shipped_module_left_out_of_modules_mounts_nothing_and_never_runs(app: Application) -> laravel::Result<()> {
    let owner = support::user("not-installed@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;

    app.get("/probe/notes")
        .with_cookies_from(&signed_in)
        .await
        .assert_not_found();
    app.command("probe:count").await.assert_failed();
    app.command("module:on probe")
        .await
        .assert_failed()
        .assert_error_output_contains("No modules are installed on this OS.");
    let space = work(owner.id).await?;
    assert_eq!(
        grants::set(
            owner.id,
            issued.connection_id,
            probe::WRITE,
            GrantScope::Space(space),
            GrantMode::Allow
        )
        .await?,
        Change::CapabilityMissing
    );

    let now = laravel::now().timestamp();
    db::table("grants")
        .insert(values! {
            user_id: owner.id,
            connection_id: issued.connection_id,
            capability: "probe.write",
            mode: "allow",
            created_at: now,
            updated_at: now,
        })
        .await?;
    let retired = db::table("audit_entries")
        .insert_get_id(
            values! {
                user_id: owner.id,
                inbox_position: app::inbox::next_position(owner.id).await?,
                connection_id: issued.connection_id,
                capability: "probe.write",
                tool: probe::TOOL,
                outcome: "succeeded",
                started_at: now,
                finished_at: now,
            },
            "id",
        )
        .await?;

    assert!(support::tool_names(&app, &issued.token).await.is_empty());
    let (status, unknown) = write(&app, &issued.token, "Never runs").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(unknown["error"]["code"], -32602);
    assert_eq!(entry_count(&owner).await?, 1);

    let permissions = grants::permissions(owner.id, issued.connection_id)
        .await?
        .unwrap_or_default();
    let keys: Vec<&str> = permissions.iter().map(|permission| permission.capability).collect();
    assert_eq!(keys, vec!["notifications.send", "agents.create"]);

    let shown = app.get(format!("/inbox/{retired}")).with_cookies_from(&signed_in).await;
    let page = shown.assert_inertia();
    let selected = page.prop("selectedEntry").cloned().unwrap_or_default();
    assert_eq!(selected["capability"], "probe.write");
    assert_eq!(selected["capabilityTitle"], Value::Null);
    assert_eq!(selected["tool"], probe::TOOL);
    assert_eq!(selected["toolTitle"], Value::Null);

    db::table("modules")
        .insert(values! {
            key: "probe",
            enabled: true,
            updated_at: now,
        })
        .await?;
    assert!(!modules::is_on(probe::KEY).await);
    app.job(SweepNotes).await.assert_deleted();

    Ok(())
}

#[laravel::test(app = race_app)]
async fn no_admission_commits_after_module_off_commits(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let owner = support::user("race@example.com").await?;
    let issued = granted(&owner, Client::ClaudeAi).await?;

    if db::default_connection()?.driver() == Driver::Postgres {
        module_off_waits_for_an_admission_holding_the_module().await?;
        an_admission_waits_for_module_off_and_then_sees_it(&app, &owner, &issued.token).await?;
    }
    racing_calls_split_cleanly_around_module_off(&app, &owner, &issued.token).await?;

    Ok(())
}

async fn module_off_waits_for_an_admission_holding_the_module() -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;

    let mut admission = db::begin().await?;
    let held: Vec<bool> = db::query!(admission, "SELECT enabled FROM modules WHERE key = 'probe' FOR SHARE")
        .select_as()
        .await?;
    assert_eq!(held, vec![true]);

    let off = laravel::task::spawn(async { modules::turn(probe::KEY, Switch::Off).await });
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(
        !off.is_finished(),
        "module:off waits for an admission that holds the module row"
    );

    admission.commit().await?;
    let turned = off.await.expect("module:off finished")?;
    assert_eq!(turned, Turned::Changed);
    assert!(!modules::is_on(probe::KEY).await);

    Ok(())
}

async fn an_admission_waits_for_module_off_and_then_sees_it(
    app: &Application,
    owner: &User,
    token: &str,
) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let notes = notes_of(owner).await?.len();

    let mut off = db::begin().await?;
    db::query!(off, "UPDATE modules SET enabled = FALSE WHERE key = 'probe'")
        .update()
        .await?;

    let (racing_app, racing_token) = (app.clone(), token.to_owned());
    let call = laravel::task::spawn(async move { write(&racing_app, &racing_token, "Raced module:off").await });
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!call.is_finished(), "an admission waits for module:off to commit");

    off.commit().await?;
    let (_, response) = call.await.expect("the call finished");
    assert_eq!(structured(&response)["reason"], "module_off");
    assert_eq!(latest_entry(owner).await?.reason, Some(Reason::ModuleOff));
    assert_eq!(notes_of(owner).await?.len(), notes);

    Ok(())
}

async fn racing_calls_split_cleanly_around_module_off(
    app: &Application,
    owner: &User,
    token: &str,
) -> laravel::Result<()> {
    modules::turn(probe::KEY, Switch::On).await?;
    let first = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .max(AuditEntry::id)
        .await?
        .unwrap_or(0);
    let notes_before = notes_of(owner).await?.len();
    let space = work(owner.id).await?;

    let workers: Vec<_> = (0..4)
        .map(|worker| {
            let (racing_app, racing_token) = (app.clone(), token.to_owned());
            laravel::task::spawn(async move {
                for round in 0..200 {
                    let body = format!("Race {worker}-{round}");
                    let (_, response) = write_in(&racing_app, &racing_token, space, &body).await;
                    if structured(&response)["reason"] == "module_off" {
                        break;
                    }
                }
            })
        })
        .collect();

    for _ in 0..400 {
        if notes_of(owner).await?.len() >= notes_before + 4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(modules::turn(probe::KEY, Switch::Off).await?, Turned::Changed);
    for worker in workers {
        worker.await.expect("the worker finished");
    }

    let entries = AuditEntry::query()
        .filter(
            AuditEntry::user_id.eq(owner.id)
                & AuditEntry::id.gt(first)
                & AuditEntry::capability.eq(probe::WRITE.as_str()),
        )
        .order_by(AuditEntry::id.asc())
        .get()
        .await?;
    let refused: Vec<i64> = entries
        .iter()
        .filter(|entry| entry.outcome == Some(Outcome::Refused))
        .map(|entry| entry.id)
        .collect();
    let admitted: Vec<&AuditEntry> = entries
        .iter()
        .filter(|entry| entry.outcome != Some(Outcome::Refused))
        .collect();

    assert!(
        entries
            .iter()
            .filter(|entry| entry.outcome == Some(Outcome::Refused))
            .all(|entry| entry.reason == Some(Reason::ModuleOff))
    );
    let (Some(last_admitted), Some(first_refused)) = (admitted.last(), refused.first()) else {
        panic!("calls ran on both sides of module:off");
    };
    assert!(
        last_admitted.id < *first_refused,
        "every admission committed before module:off, and every refusal after it"
    );
    let succeeded = admitted
        .iter()
        .filter(|entry| entry.outcome == Some(Outcome::Succeeded))
        .count();
    assert_eq!(notes_of(owner).await?.len() - notes_before, succeeded);

    let (_, after) = write(app, token, "After the race").await;
    assert_eq!(structured(&after)["reason"], "module_off");

    Ok(())
}

#[test]
fn module_code_never_registers_itself_through_crate_wide_discovery() {
    let samples = [
        ("#[command(\"memory:compact\")]\npub async fn compact() {}", true),
        ("#[laravel::console::command(\"memory:compact\")]", true),
        ("#[schedule::tasks]\nfn schedule(schedule: &mut Schedule) {}", true),
        ("#[laravel::schedule::tasks]", true),
        ("use laravel::schedule::tasks;\n#[tasks]", true),
        (
            "#[derive(clap::Parser)]\n#[command(name = \"memory:compact\")]\npub struct Compact;",
            false,
        ),
        ("mount.commands().add::<Compact>();", false),
    ];
    for (source, discovered) in samples {
        assert_eq!(uses_crate_wide_discovery(source), discovered, "{source}");
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/modules");
    let mut offenders = Vec::new();
    collect_discovery(&root, &mut offenders);
    assert!(
        offenders.is_empty(),
        "register module commands and schedules through Mount, not #[command] or #[schedule::tasks]: {offenders:?}"
    );
}

fn uses_crate_wide_discovery(source: &str) -> bool {
    let compact: String = source.chars().filter(|ch| !ch.is_whitespace()).collect();
    compact.contains("#[command(\"")
        || compact.contains("console::command(\"")
        || compact.contains("schedule::tasks")
        || compact.contains("#[tasks]")
}

fn collect_discovery(path: &Path, offenders: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_discovery(&path, offenders);
        } else if path.extension().is_some_and(|extension| extension == "rs")
            && fs::read_to_string(&path).is_ok_and(|source| uses_crate_wide_discovery(&source))
        {
            offenders.push(path.display().to_string());
        }
    }
}
