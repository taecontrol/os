mod support;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use app::agents::{self, Issued};
use app::capabilities::CapabilityKey;
use app::clients::Client;
use app::grants::{self, Change, GrantScope};
use app::models::{AuditEntry, Connection, GrantMode, Outcome, Reason, User};
use app::modules::notes::text::{self, Body, Tags, Terms, Title};
use app::modules::notes::{self, store};
use app::modules::{self, Switch};
use app::spaces::{self, Saved, SpaceId, SpaceName};
use laravel::config::database::ConnectionConfig;
use laravel::db::sqlx::{AssertSqlSafe, Postgres};
use laravel::db::{self, DatabaseManager, col, values};
use laravel::model::update;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use support::{call_tool, latest_entry, structured};

const NOTES_TOOLS: [&str; 11] = [
    "search_notes",
    "get_note",
    "list_note_tags",
    "read_note_attachment",
    "download_note_attachment",
    "create_note",
    "update_note",
    "delete_note",
    "attach_to_note",
    "upload_to_note",
    "remove_note_attachment",
];

fn notes_app() -> Application {
    app::testing::configure()
        .with_env("MODULES", "notes")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .create()
}

fn race_app() -> Application {
    let (connection, url) = match std::env::var("DATABASE_URL") {
        Ok(url) if url.starts_with("postgres") => {
            let base = url.rsplit_once('/').map_or(url.as_str(), |(base, _)| base);
            ("postgres", format!("{base}/os_notes_race"))
        }
        _ => ("sqlite", "sqlite://storage/app/notes-race.sqlite?mode=rwc".to_owned()),
    };
    app::testing::shipping(app::shipped())
        .with_env("MODULES", "notes")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .with_env("DB_CONNECTION", connection)
        .with_env("DATABASE_URL", url)
        .create()
}

async fn space(owner: &User, name: &str) -> laravel::Result<SpaceId> {
    let parsed = SpaceName::parse(name).expect("a valid Space name");
    match spaces::create(owner.id, &parsed).await? {
        Saved::Saved(space) => Ok(SpaceId::new(space.id)),
        Saved::Duplicate(_) | Saved::Missing => {
            let listed = spaces::list(owner.id).await?;
            let found = listed.into_iter().find(|space| space.name == name);
            Ok(SpaceId::new(found.expect("the Space exists").id))
        }
    }
}

async fn allow(owner: &User, connection_id: i64, space: SpaceId, keys: &[CapabilityKey]) -> laravel::Result<()> {
    for key in keys {
        assert_eq!(
            grants::set(
                owner.id,
                connection_id,
                *key,
                GrantScope::Space(space),
                GrantMode::Allow
            )
            .await?,
            Change::Applied
        );
    }
    Ok(())
}

async fn agent(
    owner: &User,
    client: Client,
    name: &str,
    reach: &[(SpaceId, &[CapabilityKey])],
) -> laravel::Result<Issued> {
    let issued = support::connection(owner, client, 30).await?;
    update!(Connection::query().filter(Connection::id.eq(issued.connection_id)) { name: name }).await?;
    for (space, keys) in reach {
        allow(owner, issued.connection_id, *space, keys).await?;
    }
    Ok(issued)
}

async fn turn_on() -> laravel::Result<()> {
    modules::turn(notes::KEY, Switch::On).await?;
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

async fn create(app: &Application, issued: &Issued, space: SpaceId, title: &str, body: &str, tags: &[&str]) -> i64 {
    let created = succeed(
        app,
        issued,
        "create_note",
        json!({ "space": space.get(), "title": title, "body": body, "tags": tags }),
    )
    .await;
    created["note"]["id"].as_i64().expect("a created note has an id")
}

async fn user_note(owner: &User, space: SpaceId, title: &str, body: &str, tags: &[&str]) -> laravel::Result<i64> {
    let now = laravel::now().timestamp();
    let id = db::table("notes")
        .insert_get_id(
            values! {
                user_id: owner.id,
                space_id: space.get(),
                title: title,
                body: body,
                search_key: text::search_key(title, body),
                version: 1_i64,
                created_at: now,
                updated_at: now,
            },
            "id",
        )
        .await?;
    for tag in tags {
        db::table("note_tags")
            .insert(values! { user_id: owner.id, note_id: id, tag: *tag })
            .await?;
    }
    Ok(id)
}

fn keys(value: &Value) -> BTreeSet<String> {
    value
        .as_object()
        .map(|object| object.keys().cloned().collect())
        .unwrap_or_default()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn ids(found: &Value) -> Vec<i64> {
    found["notes"]
        .as_array()
        .map(|notes| notes.iter().filter_map(|note| note["id"].as_i64()).collect())
        .unwrap_or_default()
}

async fn note_count(owner: &User) -> laravel::Result<u64> {
    db::table("notes").filter(col("user_id").eq(owner.id)).count().await
}

async fn tag_count(owner: &User) -> laravel::Result<u64> {
    db::table("note_tags").filter(col("user_id").eq(owner.id)).count().await
}

async fn signed_in(app: &Application, owner: &User) -> TestResponse {
    support::sign_in(app, &owner.email, support::PASSWORD).await
}

#[laravel::test]
async fn text_rules_normalize_titles_bodies_tags_and_queries() {
    assert_eq!(text::fold("Café ÑANDÚ"), "cafe nandu");
    assert_eq!(text::fold("İstanbul"), "istanbul");
    assert_eq!(text::fold("Entrega a 20 ℃"), "entrega a 20 °c");
    assert_eq!(text::fold("ΚΟΣΜΟΣ"), text::fold("κόσμος"));

    assert_eq!(
        Title::parse("  Café  ").map(|title| title.as_str().to_owned()),
        Ok("Café".to_owned())
    );
    assert!(Title::parse("   ").is_err());
    assert!(Title::parse("one\ntwo").is_err());
    assert!(Title::parse("a\u{202E}b").is_err());
    assert!(Title::parse("Primera\u{2028}Segunda").is_err());
    assert!(Title::parse("Primera\u{2029}Segunda").is_err());
    assert!(Title::parse(&"x".repeat(201)).is_err());
    assert!(Title::parse(&"é".repeat(200)).is_ok());

    assert_eq!(Body::parse("").map(|body| body.as_str().to_owned()), Ok(String::new()));
    assert_eq!(
        Body::parse("a\r\nb\rc\td").map(|body| body.as_str().to_owned()),
        Ok("a\nb\nc\td".to_owned())
    );
    assert!(Body::parse("bell\u{0007}").is_err());
    assert!(Body::parse("Entrada\u{0085}Salida").is_ok());
    assert!(Body::parse(&"x".repeat(50_001)).is_err());
    assert!(Body::parse(&"x".repeat(50_000)).is_ok());

    let tags = Tags::parse(&["Viaje", "compras", "VIAJE", "año-2026", "a_b"]).expect("valid tags");
    assert_eq!(tags.names(), vec!["a_b", "año-2026", "compras", "viaje"]);
    for bad in ["two words", "#tag", "", "dot.ted", "½"] {
        assert!(Tags::parse(&[bad]).is_err(), "{bad}");
    }
    assert!(Tags::parse(&["x".repeat(33)]).is_err());
    assert!(Tags::parse(&vec!["a"; 17]).is_err());
    assert!(Tags::filters(&["a", "b", "c", "d", "e"]).is_err());

    let terms = Terms::parse(r#"Café  "lista   de compras" 100% a_b hola!"#).expect("valid query");
    assert_eq!(
        terms.patterns(),
        vec!["%cafe%", "%lista de compras%", "%100!%%", "%a!_b%", "%hola!!%"]
    );
    assert!(Terms::parse(r#"  "" "#).is_err());
    assert!(Terms::parse("a b c d e f g h i").is_err());
    assert_eq!(Terms::within_limits("a b c d e f g h i").patterns().len(), 8);

    let body = format!("# Heading\n\n{} **needle** in the hay.", "word ".repeat(30));
    let excerpt = text::excerpt(&body, &Terms::parse("NEEDLE").expect("valid query"));
    assert!(excerpt.starts_with('…'), "{excerpt}");
    assert!(excerpt.contains("needle in the hay."), "{excerpt}");
    assert!(!excerpt.contains("**"), "{excerpt}");
    assert_eq!(text::excerpt("- one\n- [x] two", &Terms::default()), "one two");
}

#[laravel::test(app = notes_app)]
async fn notes_starts_off_and_its_six_tools_appear_only_while_it_is_on(app: Application) -> laravel::Result<()> {
    let owner = support::user("lifecycle@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(
        &owner,
        Client::ClaudeAi,
        "Claude laptop",
        &[(personal, &[notes::READ, notes::WRITE])],
    )
    .await?;
    let stranger = support::connection(&owner, Client::Codex, 30).await?;

    assert!(support::tool_names(&app, &writer.token).await.is_empty());
    let refused = call(&app, &writer, "search_notes", json!({})).await;
    assert_eq!(refused["result"]["isError"], true);
    assert_eq!(structured(&refused)["outcome"], "refused");
    assert_eq!(structured(&refused)["reason"], "module_off");
    let entry = latest_entry(&owner).await?;
    assert_eq!(entry.capability.as_deref(), Some("notes.read"));
    assert_eq!(entry.tool.as_deref(), Some("search_notes"));
    assert_eq!(entry.reason, Some(Reason::ModuleOff));

    let (_, ungranted) = call_tool(
        &app,
        &stranger.token,
        "create_note",
        json!({ "space": personal.get(), "title": "x", "body": "" }),
    )
    .await;
    assert_eq!(structured(&ungranted)["reason"], "not_granted");
    let entry = latest_entry(&owner).await?;
    assert_eq!(entry.tool.as_deref(), Some("create_note"));
    assert_eq!(entry.reason, Some(Reason::NotGranted));

    turn_on().await?;
    let mut expected = vec!["list_spaces"];
    expected.extend(NOTES_TOOLS);
    assert_eq!(support::tool_names(&app, &writer.token).await, expected);
    assert!(support::tool_names(&app, &stranger.token).await.is_empty());

    let listed = succeed(&app, &writer, "list_spaces", json!({})).await;
    assert_eq!(listed["spaces"][0]["name"], "Personal");
    assert_eq!(
        listed["spaces"][0]["capabilities"],
        json!(["notes.read", "notes.write"])
    );
    assert_eq!(listed["spaces"][0]["tools"], json!(NOTES_TOOLS));

    let (_, still_ungranted) = call_tool(&app, &stranger.token, "search_notes", json!({})).await;
    assert_eq!(structured(&still_ungranted)["reason"], "not_granted");

    modules::turn(notes::KEY, Switch::Off).await?;
    assert!(support::tool_names(&app, &writer.token).await.is_empty());
    let off = call(&app, &writer, "get_note", json!({ "id": 1 })).await;
    assert_eq!(structured(&off)["reason"], "module_off");

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn agents_create_read_search_update_and_delete_notes(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("crud@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(
        &owner,
        Client::ClaudeAi,
        "Claude laptop",
        &[(personal, &[notes::READ, notes::WRITE])],
    )
    .await?;

    let created = succeed(
        &app,
        &writer,
        "create_note",
        json!({
            "space": personal.get(),
            "title": "  Café: proveedores ",
            "body": "# Tostadores\r\n\r\n- **Puerto Blest**: blend de la casa",
            "tags": ["Compras", "cafe", "compras"],
            "purpose": "Saving the supplier list",
            "session": "pantry-2026"
        }),
    )
    .await;
    assert_eq!(created["outcome"], "created");
    assert_eq!(keys(&created["note"]), set(&["id", "space", "version", "updated_at"]));
    assert_eq!(created["note"]["version"], 1);
    assert_eq!(
        created["note"]["space"],
        json!({ "id": personal.get(), "name": "Personal" })
    );
    let id = created["note"]["id"].as_i64().expect("an id");
    let entry = latest_entry(&owner).await?;
    assert_eq!(entry.tool.as_deref(), Some("create_note"));
    assert_eq!(entry.capability.as_deref(), Some("notes.write"));
    assert_eq!(entry.outcome, Some(Outcome::Succeeded));
    assert_eq!(entry.claimed_purpose.as_deref(), Some("Saving the supplier list"));
    assert_eq!(entry.space_id, Some(personal.get()));

    let read = succeed(&app, &writer, "get_note", json!({ "id": id })).await;
    assert_eq!(read["outcome"], "found");
    assert_eq!(read["note"]["title"], "Café: proveedores");
    assert_eq!(
        read["note"]["body"],
        "# Tostadores\n\n- **Puerto Blest**: blend de la casa"
    );
    assert_eq!(read["note"]["tags"], json!(["cafe", "compras"]));
    assert_eq!(read["note"]["version"], 1);
    assert_eq!(read["note"]["created_by"], "this_connection");
    assert_eq!(read["note"]["edited_by"], "this_connection");
    let scoped = succeed(&app, &writer, "get_note", json!({ "id": id, "space": personal.get() })).await;
    assert_eq!(scoped["note"], read["note"]);

    let empty = succeed(
        &app,
        &writer,
        "create_note",
        json!({ "space": personal.get(), "title": "Llamar a Ana", "body": "" }),
    )
    .await;
    let empty_id = empty["note"]["id"].as_i64().expect("an id");

    let found = succeed(&app, &writer, "search_notes", json!({})).await;
    assert_eq!(ids(&found), vec![empty_id, id]);
    assert_eq!(found["next_cursor"], Value::Null);
    assert_eq!(
        found["notes"][1]["excerpt"],
        "Tostadores Puerto Blest: blend de la casa"
    );
    assert_eq!(found["notes"][1]["space"]["name"], "Personal");
    assert!(found["notes"][1].get("body").is_none());

    let tags = succeed(&app, &writer, "list_note_tags", json!({})).await;
    assert_eq!(tags, json!({ "outcome": "listed", "tags": ["cafe", "compras"] }));

    let updated = succeed(
        &app,
        &writer,
        "update_note",
        json!({ "space": personal.get(), "id": id, "expected_version": 1, "body": "Updated list." }),
    )
    .await;
    assert_eq!(updated["outcome"], "updated");
    assert_eq!(keys(&updated["note"]), set(&["id", "space", "version", "updated_at"]));
    assert_eq!(updated["note"]["version"], 2);
    let reread = succeed(&app, &writer, "get_note", json!({ "id": id })).await;
    assert_eq!(reread["note"]["title"], "Café: proveedores");
    assert_eq!(reread["note"]["body"], "Updated list.");
    assert_eq!(reread["note"]["tags"], json!(["cafe", "compras"]));

    let cleared = succeed(
        &app,
        &writer,
        "update_note",
        json!({ "space": personal.get(), "id": id, "expected_version": 2, "tags": [] }),
    )
    .await;
    assert_eq!(cleared["note"]["version"], 3);
    assert_eq!(
        succeed(&app, &writer, "get_note", json!({ "id": id })).await["note"]["tags"],
        json!([])
    );
    assert_eq!(tag_count(&owner).await?, 0);

    let deleted = succeed(
        &app,
        &writer,
        "delete_note",
        json!({ "space": personal.get(), "id": id, "expected_version": 3 }),
    )
    .await;
    assert_eq!(
        deleted,
        json!({ "outcome": "deleted", "note": { "id": id, "space": { "id": personal.get(), "name": "Personal" } } })
    );
    let gone = call(&app, &writer, "get_note", json!({ "id": id })).await;
    assert_eq!(
        structured(&gone),
        &json!({ "outcome": "not_found", "reason": "not_found" })
    );
    let entry = latest_entry(&owner).await?;
    assert_eq!(entry.tool.as_deref(), Some("get_note"));
    assert_eq!(entry.outcome, Some(Outcome::Failed));
    assert_eq!(entry.reason, Some(Reason::NotFound));

    let entries = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .order_by(AuditEntry::id.asc())
        .get()
        .await?;
    let tools: Vec<&str> = entries.iter().filter_map(|entry| entry.tool.as_deref()).collect();
    assert_eq!(
        tools,
        vec![
            "create_note",
            "get_note",
            "get_note",
            "create_note",
            "search_notes",
            "list_note_tags",
            "update_note",
            "get_note",
            "update_note",
            "get_note",
            "delete_note",
            "get_note"
        ]
    );
    let recorded = serde_json::to_string(&entries)?;
    for secret in ["Café", "proveedores", "Tostadores", "Updated list", "Llamar"] {
        assert!(!recorded.contains(secret), "audit entries hold note content `{secret}`");
    }

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn invalid_input_is_refused_after_the_grant_check_and_writes_nothing(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("invalid@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(
        &owner,
        Client::ClaudeAi,
        "Claude laptop",
        &[(personal, &[notes::READ, notes::WRITE])],
    )
    .await?;
    let stranger = support::connection(&owner, Client::Codex, 30).await?;
    let id = create(&app, &writer, personal, "Original", "Body", &["keep"]).await;
    let space_id = personal.get();

    let cases = [
        (
            "create_note",
            json!({ "space": space_id, "title": "x", "body": "y", "color": "red" }),
        ),
        ("create_note", json!({ "space": space_id, "title": "   ", "body": "" })),
        (
            "create_note",
            json!({ "space": space_id, "title": "one\ntwo", "body": "" }),
        ),
        (
            "create_note",
            json!({ "space": space_id, "title": "x", "body": "a".repeat(50_001) }),
        ),
        (
            "create_note",
            json!({ "space": space_id, "title": "x", "body": "", "tags": ["two words"] }),
        ),
        (
            "create_note",
            json!({ "space": space_id, "title": "x", "body": "", "tags": vec!["t"; 17] }),
        ),
        ("create_note", json!({ "space": space_id, "title": "x" })),
        (
            "create_note",
            json!({ "space": space_id, "title": "x", "body": "", "purpose": "p".repeat(201) }),
        ),
        (
            "update_note",
            json!({ "space": space_id, "id": id, "expected_version": 1 }),
        ),
        (
            "update_note",
            json!({ "space": space_id, "id": id, "expected_version": 1, "title": null }),
        ),
        (
            "update_note",
            json!({ "space": space_id, "id": id, "expected_version": 0, "title": "x" }),
        ),
        (
            "update_note",
            json!({ "space": space_id, "id": id, "expected_version": 1, "title": "" }),
        ),
        (
            "update_note",
            json!({ "space": space_id, "id": id, "expected_version": 1, "title": "x", "version": 2 }),
        ),
        (
            "delete_note",
            json!({ "space": space_id, "id": "1", "expected_version": 1 }),
        ),
        ("delete_note", json!({ "space": space_id, "id": id })),
        ("search_notes", json!({ "query": "" })),
        ("search_notes", json!({ "query": "a b c d e f g h i" })),
        ("search_notes", json!({ "query": "q".repeat(201) })),
        ("search_notes", json!({ "tags": ["a", "b", "c", "d", "e"] })),
        ("search_notes", json!({ "limit": 51 })),
        ("search_notes", json!({ "limit": 0 })),
        ("search_notes", json!({ "cursor": "not-a-cursor" })),
        ("search_notes", json!({ "sort": "title" })),
        ("get_note", json!({ "id": 0 })),
        ("get_note", json!({})),
        ("list_note_tags", json!({ "query": "x" })),
    ];
    for (tool, arguments) in cases {
        let response = call(&app, &writer, tool, arguments.clone()).await;
        assert_eq!(response["result"]["isError"], true, "{tool} {arguments}");
        assert_eq!(
            structured(&response),
            &json!({ "outcome": "invalid", "reason": "invalid_input" }),
            "{tool} {arguments}"
        );
        let entry = latest_entry(&owner).await?;
        assert_eq!(entry.tool.as_deref(), Some(tool));
        assert_eq!(entry.reason, Some(Reason::InvalidInput));
    }

    let (_, ungranted) = call_tool(
        &app,
        &stranger.token,
        "create_note",
        json!({ "space": space_id, "title": "  " }),
    )
    .await;
    assert_eq!(structured(&ungranted)["reason"], "not_granted");

    assert_eq!(note_count(&owner).await?, 1);
    let kept = succeed(&app, &writer, "get_note", json!({ "id": id })).await;
    assert_eq!(kept["note"]["title"], "Original");
    assert_eq!(kept["note"]["version"], 1);
    assert_eq!(kept["note"]["tags"], json!(["keep"]));

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn missing_wrong_space_and_foreign_notes_answer_identically(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("hidden@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let work = space(&owner, "Work").await?;
    let both: &[CapabilityKey] = &[notes::READ, notes::WRITE];
    let writer = agent(
        &owner,
        Client::ClaudeAi,
        "Claude laptop",
        &[(personal, both), (work, both)],
    )
    .await?;
    let in_work = create(&app, &writer, work, "Work plan", "Quarterly goals", &[]).await;

    let other = support::user("other@example.com").await?;
    let theirs = space(&other, "Personal").await?;
    let foreigner = agent(&other, Client::ClaudeAi, "Their agent", &[(theirs, both)]).await?;
    let foreign = create(&app, &foreigner, theirs, "Their secret", "Hidden", &[]).await;
    let missing = in_work.max(foreign) + 1_000_000;

    let answers = async |tool: &str, extra: Value| {
        let mut seen = Vec::new();
        for id in [in_work, foreign, missing] {
            let mut arguments = json!({ "space": personal.get(), "id": id });
            if let (Value::Object(arguments), Value::Object(extra)) = (&mut arguments, extra.clone()) {
                arguments.extend(extra);
            }
            let response = call(&app, &writer, tool, arguments).await;
            seen.push(serde_json::to_string(&response["result"]).expect("a result"));
        }
        seen
    };
    for (tool, extra, outcome) in [
        ("get_note", json!({}), "not_found"),
        (
            "update_note",
            json!({ "expected_version": 1, "title": "Hijacked" }),
            "not_updated",
        ),
        ("delete_note", json!({ "expected_version": 1 }), "not_deleted"),
    ] {
        let seen = answers(tool, extra).await;
        assert_eq!(seen[0], seen[1], "{tool}");
        assert_eq!(seen[1], seen[2], "{tool}");
        assert!(seen[0].contains(&format!("\"outcome\":\"{outcome}\"")), "{}", seen[0]);
        assert!(seen[0].contains("\"reason\":\"not_found\""), "{}", seen[0]);
        assert_eq!(latest_entry(&owner).await?.reason, Some(Reason::NotFound));
    }

    let mut unscoped = Vec::new();
    for id in [foreign, missing] {
        let response = call(&app, &writer, "get_note", json!({ "id": id })).await;
        unscoped.push(serde_json::to_string(&response["result"])?);
    }
    assert_eq!(unscoped[0], unscoped[1]);

    assert_eq!(
        succeed(&app, &writer, "get_note", json!({ "id": in_work })).await["note"]["title"],
        "Work plan"
    );
    assert_eq!(
        succeed(&app, &foreigner, "get_note", json!({ "id": foreign })).await["note"]["title"],
        "Their secret"
    );

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn stale_versions_change_nothing_and_never_disclose_the_current_version(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("versions@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(
        &owner,
        Client::ClaudeAi,
        "Claude laptop",
        &[(personal, &[notes::READ, notes::WRITE])],
    )
    .await?;
    let id = create(&app, &writer, personal, "Shopping", "Milk", &[]).await;
    let space_id = personal.get();

    succeed(
        &app,
        &writer,
        "update_note",
        json!({ "space": space_id, "id": id, "expected_version": 1, "body": "Milk, eggs" }),
    )
    .await;

    let stale = call(
        &app,
        &writer,
        "update_note",
        json!({ "space": space_id, "id": id, "expected_version": 1, "body": "Milk, eggs" }),
    )
    .await;
    assert_eq!(
        structured(&stale),
        &json!({ "outcome": "not_updated", "reason": "version_conflict" })
    );
    let text = stale["result"]["content"][0]["text"].as_str().unwrap_or_default();
    assert!(!text.contains('2'), "{text}");
    assert_eq!(latest_entry(&owner).await?.reason, Some(Reason::VersionConflict));

    let unchanged_content = succeed(
        &app,
        &writer,
        "update_note",
        json!({ "space": space_id, "id": id, "expected_version": 2, "body": "Milk, eggs" }),
    )
    .await;
    assert_eq!(unchanged_content["note"]["version"], 3);

    let stale_delete = call(
        &app,
        &writer,
        "delete_note",
        json!({ "space": space_id, "id": id, "expected_version": 2 }),
    )
    .await;
    assert_eq!(
        structured(&stale_delete),
        &json!({ "outcome": "not_deleted", "reason": "version_conflict" })
    );

    let current = succeed(&app, &writer, "get_note", json!({ "id": id })).await;
    assert_eq!(current["note"]["body"], "Milk, eggs");
    assert_eq!(current["note"]["version"], 3);

    Ok(())
}

#[laravel::test(app = race_app)]
async fn racing_updates_with_one_expected_version_save_exactly_once(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    turn_on().await?;
    let owner = support::user("race@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(
        &owner,
        Client::ClaudeAi,
        "Claude laptop",
        &[(personal, &[notes::READ, notes::WRITE])],
    )
    .await?;
    let id = create(&app, &writer, personal, "Contested", "Original", &[]).await;

    let racers: Vec<_> = (0..6)
        .map(|racer| {
            let (racing_app, token) = (app.clone(), writer.token.clone());
            laravel::task::spawn(async move {
                let arguments = json!({ "space": personal.get(), "id": id, "expected_version": 1, "body": format!("Racer {racer}") });
                let (_, response) = call_tool(&racing_app, &token, "update_note", arguments).await;
                structured(&response).clone()
            })
        })
        .collect();
    let mut outcomes = Vec::new();
    for racer in racers {
        outcomes.push(racer.await.expect("the racer finished"));
    }

    let saved = outcomes
        .iter()
        .filter(|outcome| outcome["outcome"] == "updated")
        .count();
    let conflicts = outcomes
        .iter()
        .filter(|outcome| **outcome == json!({ "outcome": "not_updated", "reason": "version_conflict" }))
        .count();
    assert_eq!((saved, conflicts), (1, 5), "{outcomes:?}");
    let current = succeed(&app, &writer, "get_note", json!({ "id": id })).await;
    assert_eq!(current["note"]["version"], 2);
    assert!(
        current["note"]["body"]
            .as_str()
            .unwrap_or_default()
            .starts_with("Racer ")
    );

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn reads_name_authors_relative_to_the_calling_connection_only(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("authors@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let both: &[CapabilityKey] = &[notes::READ, notes::WRITE];
    let laptop = agent(&owner, Client::ClaudeAi, "Claude laptop", &[(personal, both)]).await?;
    let desk = agent(&owner, Client::Codex, "Codex desk", &[(personal, both)]).await?;

    let id = create(&app, &laptop, personal, "Shared plan", "Draft", &[]).await;
    let from_desk = succeed(&app, &desk, "get_note", json!({ "id": id })).await;
    assert_eq!(from_desk["note"]["created_by"], "another_connection");
    assert_eq!(from_desk["note"]["edited_by"], "another_connection");

    succeed(
        &app,
        &desk,
        "update_note",
        json!({ "space": personal.get(), "id": id, "expected_version": 1, "body": "Reviewed" }),
    )
    .await;
    let from_laptop = succeed(&app, &laptop, "get_note", json!({ "id": id })).await;
    assert_eq!(from_laptop["note"]["created_by"], "this_connection");
    assert_eq!(from_laptop["note"]["edited_by"], "another_connection");

    user_note(&owner, personal, "Written by hand", "Mine", &[]).await?;
    let found = succeed(&app, &laptop, "search_notes", json!({ "query": "hand" })).await;
    assert_eq!(found["notes"][0]["created_by"], "user");
    assert_eq!(found["notes"][0]["edited_by"], "user");

    let everything = format!("{from_desk}{from_laptop}{found}");
    for leak in ["Claude laptop", "Codex desk", "connection_id"] {
        assert!(!everything.contains(leak), "a read disclosed `{leak}`");
    }

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn search_folds_accents_escapes_symbols_matches_any_word_and_every_phrase_and_tag(
    app: Application,
) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("search@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(
        &owner,
        Client::ClaudeAi,
        "Claude laptop",
        &[(personal, &[notes::READ, notes::WRITE])],
    )
    .await?;

    let cafe = create(
        &app,
        &writer,
        personal,
        "Café con leche",
        "Desayuno",
        &["compras", "cafe"],
    )
    .await;
    let nandu = create(
        &app,
        &writer,
        personal,
        "Avistamiento",
        "Un ÑANDÚ cerca del río",
        &["viaje"],
    )
    .await;
    let percent = create(
        &app,
        &writer,
        personal,
        "Descuento",
        "Rebaja del 100% hoy",
        &["compras"],
    )
    .await;
    let thousand = create(&app, &writer, personal, "Inventario", "Quedan 1000 cajas", &[]).await;
    let underscore = create(&app, &writer, personal, "Variables", "usar a_b siempre", &[]).await;
    let axb = create(&app, &writer, personal, "Otra", "usar axb nunca", &[]).await;
    let bang = create(&app, &writer, personal, "Saludo", "¡hola! amigos", &[]).await;
    let holax = create(&app, &writer, personal, "Ruido", "holax amigos", &[]).await;
    let celsius = create(
        &app,
        &writer,
        personal,
        "Entrega a 20 ℃",
        "",
        &["árbol", "zeta", "azul"],
    )
    .await;
    let greek = create(&app, &writer, personal, "ΚΟΣΜΟΣ", "", &[]).await;

    let search = async |arguments: Value| ids(&succeed(&app, &writer, "search_notes", arguments).await);
    assert_eq!(search(json!({ "query": "cafe" })).await, vec![cafe]);
    assert_eq!(search(json!({ "query": "CAFÉ" })).await, vec![cafe]);
    assert_eq!(search(json!({ "query": "nandu" })).await, vec![nandu]);
    assert_eq!(search(json!({ "query": "ÑANDÚ rio" })).await, vec![nandu, thousand]);
    assert_eq!(search(json!({ "query": "20 °c" })).await, vec![celsius]);
    assert_eq!(search(json!({ "query": "20 ℃" })).await, vec![celsius]);
    assert_eq!(search(json!({ "query": "κόσμος" })).await, vec![greek]);
    assert_eq!(search(json!({ "query": "ΚΟΣΜΟΣ" })).await, vec![greek]);
    assert_eq!(
        succeed(&app, &writer, "get_note", json!({ "id": celsius })).await["note"]["tags"],
        json!(["azul", "zeta", "árbol"])
    );
    assert_eq!(
        succeed(&app, &writer, "list_note_tags", json!({ "space": personal.get() })).await["tags"],
        json!(["azul", "cafe", "compras", "viaje", "zeta", "árbol"])
    );
    assert_eq!(search(json!({ "query": "100%" })).await, vec![percent]);
    assert_eq!(search(json!({ "query": "100" })).await, vec![thousand, percent]);
    assert_eq!(search(json!({ "query": "a_b" })).await, vec![underscore]);
    assert_eq!(search(json!({ "query": "hola!" })).await, vec![bang]);
    assert_eq!(search(json!({ "query": "hola amigos" })).await, vec![holax, bang]);
    assert_eq!(search(json!({ "query": "amigos" })).await, vec![holax, bang]);
    assert_eq!(search(json!({ "query": "\"con leche\"" })).await, vec![cafe]);
    assert!(search(json!({ "query": "\"leche con\"" })).await.is_empty());
    assert_eq!(search(json!({ "query": "cafe viaje" })).await, vec![cafe]);
    assert!(search(json!({ "query": "cafe \"viaje\"" })).await.is_empty());
    assert_eq!(search(json!({ "tags": ["compras"] })).await, vec![percent, cafe]);
    assert_eq!(search(json!({ "tags": ["compras", "cafe"] })).await, vec![cafe]);
    assert_eq!(
        search(json!({ "tags": ["COMPRAS"], "query": "rebaja" })).await,
        vec![percent]
    );
    assert!(search(json!({ "tags": ["ninguna"] })).await.is_empty());
    assert_eq!(search(json!({ "query": "usar" })).await, vec![axb, underscore]);

    let excerpt = succeed(&app, &writer, "search_notes", json!({ "query": "cerca rio" })).await;
    assert_eq!(excerpt["notes"][0]["excerpt"], "Un ÑANDÚ cerca del río");

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn pages_continue_cleanly_when_notes_share_an_update_time(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    app.freeze_time();
    let owner = support::user("pages@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(
        &owner,
        Client::ClaudeAi,
        "Claude laptop",
        &[(personal, &[notes::READ, notes::WRITE])],
    )
    .await?;
    let mut created = Vec::new();
    for index in 0..5 {
        created.push(create(&app, &writer, personal, &format!("Tied {index}"), "", &[]).await);
    }
    created.reverse();

    let mut seen = Vec::new();
    let mut cursor = Value::Null;
    for _ in 0..3 {
        let mut arguments = json!({ "limit": 2 });
        if let Some(raw) = cursor.as_str() {
            arguments["cursor"] = json!(raw);
            let (micros, id) = raw.split_once('.').expect("a cursor is micros.id");
            assert!(
                micros.bytes().all(|byte| byte.is_ascii_digit()) && id.parse::<i64>().is_ok(),
                "{raw}"
            );
        }
        let page = succeed(&app, &writer, "search_notes", arguments).await;
        seen.extend(ids(&page));
        cursor = page["next_cursor"].clone();
    }
    assert_eq!(seen, created);
    assert_eq!(cursor, Value::Null);

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn reads_cover_only_the_spaces_the_grant_admits(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("scoped@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let vault = space(&owner, "Vault").await?;
    let reader = agent(
        &owner,
        Client::ClaudeAi,
        "Claude laptop",
        &[(personal, &[notes::READ, notes::WRITE])],
    )
    .await?;
    let visible = create(&app, &reader, personal, "Groceries", "", &["compras"]).await;
    let hidden = user_note(&owner, vault, "Passwords hint", "secret stuff", &["secreto"]).await?;

    assert_eq!(
        succeed(&app, &reader, "list_note_tags", json!({})).await["tags"],
        json!(["compras"])
    );
    assert_eq!(
        ids(&succeed(&app, &reader, "search_notes", json!({})).await),
        vec![visible]
    );
    assert!(ids(&succeed(&app, &reader, "search_notes", json!({ "tags": ["secreto"] })).await).is_empty());
    assert!(ids(&succeed(&app, &reader, "search_notes", json!({ "query": "secret" })).await).is_empty());
    let hidden_read = call(&app, &reader, "get_note", json!({ "id": hidden })).await;
    assert_eq!(structured(&hidden_read)["reason"], "not_found");

    for tool in ["list_note_tags", "search_notes"] {
        let refused = call(&app, &reader, tool, json!({ "space": vault.get() })).await;
        assert_eq!(
            structured(&refused),
            &json!({ "outcome": "refused", "reason": "not_granted" })
        );
        let entry = latest_entry(&owner).await?;
        assert_eq!(entry.tool.as_deref(), Some(tool));
        assert_eq!(entry.space_id, None);
    }
    let write_elsewhere = call(
        &app,
        &reader,
        "create_note",
        json!({ "space": vault.get(), "title": "x", "body": "" }),
    )
    .await;
    assert_eq!(structured(&write_elsewhere)["reason"], "not_granted");

    let narrowed = succeed(&app, &reader, "list_note_tags", json!({ "space": personal.get() })).await;
    assert_eq!(narrowed["tags"], json!(["compras"]));

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn deleting_a_space_or_its_user_deletes_their_notes_and_tags(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("cascade@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let work = space(&owner, "Work").await?;
    let both: &[CapabilityKey] = &[notes::READ, notes::WRITE];
    let writer = agent(
        &owner,
        Client::ClaudeAi,
        "Claude laptop",
        &[(personal, both), (work, both)],
    )
    .await?;
    create(&app, &writer, work, "Work only", "", &["oficina"]).await;
    user_note(&owner, work, "Mine in work", "", &["oficina"]).await?;
    let kept = create(&app, &writer, personal, "Personal", "", &["casa"]).await;

    let bystander = support::user("bystander@example.com").await?;
    let their_space = space(&bystander, "Personal").await?;
    let theirs = agent(&bystander, Client::ClaudeAi, "Their agent", &[(their_space, both)]).await?;
    create(&app, &theirs, their_space, "Untouched", "", &["casa"]).await;

    assert!(spaces::delete(owner.id, work.get()).await?);
    assert_eq!(note_count(&owner).await?, 1);
    assert_eq!(tag_count(&owner).await?, 1);
    assert_eq!(
        ids(&succeed(&app, &writer, "search_notes", json!({})).await),
        vec![kept]
    );

    assert!(agents::revoke(owner.id, writer.connection_id).await?);
    app.command_args(["user:delete", "cascade@example.com", "--force"])
        .await
        .assert_successful();
    assert_eq!(note_count(&owner).await?, 0);
    assert_eq!(tag_count(&owner).await?, 0);
    assert_eq!(note_count(&bystander).await?, 1);
    assert_eq!(tag_count(&bystander).await?, 1);

    let ghost = support::user("raw-delete@example.com").await?;
    let ghost_space = space(&ghost, "Personal").await?;
    let ghost_agent = agent(&ghost, Client::ClaudeAi, "Ghost agent", &[(ghost_space, both)]).await?;
    create(&app, &ghost_agent, ghost_space, "Agent authored", "", &["x"]).await;
    user_note(&ghost, ghost_space, "User authored", "", &["y"]).await?;
    let ghost_id = ghost.id;
    db::query!("DELETE FROM users WHERE id = {ghost_id}").delete().await?;
    assert_eq!(note_count(&ghost).await?, 0);
    assert_eq!(tag_count(&ghost).await?, 0);

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn the_notes_screens_read_only_the_signed_in_users_notes_even_while_notes_is_off(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("screens@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let work = space(&owner, "Work").await?;
    let both: &[CapabilityKey] = &[notes::READ, notes::WRITE];
    let writer = agent(
        &owner,
        Client::ClaudeAi,
        "Claude laptop",
        &[(personal, both), (work, both)],
    )
    .await?;
    turn_on().await?;
    let cafe = create(
        &app,
        &writer,
        personal,
        "Café: proveedores",
        "# Tostadores\n\n- **Puerto Blest**",
        &["compras", "cafe"],
    )
    .await;
    let plan = create(&app, &writer, work, "Release checklist", "Run tests", &["deploy"]).await;
    let mine = user_note(&owner, personal, "Llamar a Ana", "", &["pendiente"]).await?;
    modules::turn(notes::KEY, Switch::Off).await?;

    let other = support::user("someone@example.com").await?;
    let their_space = space(&other, "Personal").await?;
    let foreign = user_note(&other, their_space, "Not yours", "", &["privado"]).await?;

    app.get("/notes").await.assert_redirect_to("/login");
    let session = signed_in(&app, &owner).await;

    let index = app.get("/notes").with_cookies_from(&session).await;
    let page = index.assert_inertia();
    page.component("Notes/Index")
        .equals("paused", true)
        .equals("total", 3)
        .equals("filters", json!({ "query": "", "space": null, "tag": null }))
        .equals("tags", json!(["cafe", "compras", "deploy", "pendiente"]))
        .equals("nextCursor", Value::Null)
        .has_count("spaces", 2)
        .has_count("notes", 3);
    let listed: Vec<i64> = page
        .prop("notes")
        .and_then(Value::as_array)
        .map(|notes| notes.iter().filter_map(|note| note["id"].as_i64()).collect())
        .unwrap_or_default();
    assert_eq!(listed, vec![mine, plan, cafe]);
    page.first("notes", |note| {
        note.equals("id", mine)
            .equals("title", "Llamar a Ana")
            .equals("space", json!({ "id": personal.get(), "name": "Personal" }))
            .equals("tags", json!(["pendiente"]))
            .has("excerpt")
            .has("updatedAt")
            .missing("body")
            .missing("version")
    });

    let searched = app.get("/notes?query=CAFE").with_cookies_from(&session).await;
    searched
        .assert_inertia()
        .equals("filters.query", "CAFE")
        .has_count("notes", 1)
        .equals("notes.0.id", cafe);
    let in_work = app
        .get(format!("/notes?space={}", work.get()))
        .with_cookies_from(&session)
        .await;
    in_work
        .assert_inertia()
        .equals("filters.space", work.get())
        .equals("tags", json!(["deploy"]))
        .has_count("notes", 1)
        .equals("notes.0.id", plan);
    let tagged = app.get("/notes?tag=Compras").with_cookies_from(&session).await;
    tagged
        .assert_inertia()
        .equals("filters.tag", "compras")
        .has_count("notes", 1)
        .equals("notes.0.id", cafe);
    let someone_elses_space = app
        .get(format!("/notes?space={}", their_space.get()))
        .with_cookies_from(&session)
        .await;
    someone_elses_space
        .assert_inertia()
        .equals("filters.space", their_space.get())
        .equals("tags", json!([]))
        .has_count("notes", 0);

    let deleted_space = space(&owner, "Temporary").await?;
    user_note(&owner, deleted_space, "Temporary note", "Gone soon", &["temp"]).await?;
    spaces::delete(owner.id, deleted_space.get()).await?;
    app.get(format!("/notes?space={}", deleted_space.get()))
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .equals("filters.space", deleted_space.get())
        .equals("tags", json!([]))
        .has_count("notes", 0);

    let shown = app.get(format!("/notes/{cafe}")).with_cookies_from(&session).await;
    shown
        .assert_inertia()
        .component("Notes/Show")
        .equals("paused", true)
        .equals("note.title", "Café: proveedores")
        .equals("note.body", "# Tostadores\n\n- **Puerto Blest**")
        .equals("note.space", json!({ "id": personal.get(), "name": "Personal" }))
        .equals("note.tags", json!(["cafe", "compras"]))
        .equals("note.edited", false)
        .equals(
            "note.createdBy",
            json!({ "kind": "connection", "name": "Claude laptop", "status": "active" }),
        )
        .equals("note.version", 1)
        .missing("tags");
    let by_hand = app.get(format!("/notes/{mine}")).with_cookies_from(&session).await;
    by_hand
        .assert_inertia()
        .equals("note.createdBy", json!({ "kind": "you" }))
        .equals("note.editedBy", json!({ "kind": "you" }));

    assert!(agents::revoke(owner.id, writer.connection_id).await?);
    let revoked = app.get(format!("/notes/{plan}")).with_cookies_from(&session).await;
    revoked.assert_inertia().equals(
        "note.createdBy",
        json!({ "kind": "connection", "name": "Claude laptop", "status": "revoked" }),
    );

    for missing in [
        format!("/notes/{foreign}"),
        "/notes/0".to_owned(),
        "/notes/999999999".to_owned(),
    ] {
        app.get(&missing).with_cookies_from(&session).await.assert_not_found();
    }
    app.post("/notes")
        .with_cookies_from(&session)
        .json(json!({ "space": personal.get(), "title": "While off", "body": "" }))
        .await
        .assert_status(StatusCode::CONFLICT);
    assert_eq!(note_count(&owner).await?, 3);

    let home = app.get("/").with_cookies_from(&session).await;
    home.assert_inertia()
        .equals("notes", json!({ "count": 3, "paused": true }));
    turn_on().await?;
    let home = app.get("/").with_cookies_from(&session).await;
    home.assert_inertia()
        .equals("notes", json!({ "count": 3, "paused": false }));
    app.get("/notes")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .equals("paused", false);

    let other_session = signed_in(&app, &other).await;
    let theirs = app.get("/notes").with_cookies_from(&other_session).await;
    theirs
        .assert_inertia()
        .equals("total", 1)
        .equals("tags", json!(["privado"]))
        .has_count("notes", 1)
        .equals("notes.0.id", foreign);

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn the_notes_list_pages_with_a_cursor_that_keeps_its_filters(app: Application) -> laravel::Result<()> {
    let owner = support::user("more@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let work = space(&owner, "Work").await?;
    let mut expected = Vec::new();
    for index in 0..32 {
        expected.push(user_note(&owner, personal, &format!("Receta {index}"), "", &["cocina"]).await?);
    }
    user_note(&owner, work, "Receta de trabajo", "", &["cocina"]).await?;
    expected.reverse();
    let session = signed_in(&app, &owner).await;

    let first = app
        .get(format!("/notes?space={}&tag=cocina&query=receta", personal.get()))
        .with_cookies_from(&session)
        .await;
    let first = first.assert_inertia();
    first.has_count("notes", 30);
    let cursor = first
        .prop("nextCursor")
        .and_then(Value::as_str)
        .expect("a next cursor")
        .to_owned();

    let second = app
        .get(format!(
            "/notes?space={}&tag=cocina&query=receta&cursor={cursor}",
            personal.get()
        ))
        .with_cookies_from(&session)
        .await;
    let second = second.assert_inertia();
    second.has_count("notes", 2).equals("nextCursor", Value::Null);
    let mut seen: Vec<i64> = Vec::new();
    for page in [&first, &second] {
        seen.extend(
            page.prop("notes")
                .and_then(Value::as_array)
                .map(|notes| notes.iter().filter_map(|note| note["id"].as_i64()).collect::<Vec<_>>())
                .unwrap_or_default(),
        );
    }
    assert_eq!(seen, expected);

    app.get("/notes?cursor=garbage")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .has_count("notes", 30);

    Ok(())
}

#[laravel::test(app = support::with_agents)]
async fn without_notes_installed_home_has_no_notes_row_and_notes_screens_do_not_exist(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("plain@example.com").await?;
    let session = signed_in(&app, &owner).await;

    app.get("/")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .equals("notes", Value::Null);
    app.get("/notes").with_cookies_from(&session).await.assert_not_found();

    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    assert!(
        !support::tool_names(&app, &issued.token)
            .await
            .iter()
            .any(|name| NOTES_TOOLS.contains(&name.as_str()))
    );
    let (_, unknown) = call_tool(&app, &issued.token, "search_notes", json!({})).await;
    assert_eq!(unknown["error"]["code"], -32602);
    let entries = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .get()
        .await?;
    assert!(entries.is_empty());

    Ok(())
}

enum IsolatedPrimary {
    Sqlite(PathBuf),
    Postgres { admin_url: String, database: String },
}

fn primary_target() -> &'static IsolatedPrimary {
    static TARGET: OnceLock<IsolatedPrimary> = OnceLock::new();
    TARGET.get_or_init(|| {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let suffix = format!("{}_{}", std::process::id(), stamp);
        match std::env::var("DATABASE_URL") {
            Ok(url) if url.starts_with("postgres") => IsolatedPrimary::Postgres {
                admin_url: url,
                database: format!("os_notes_replicas_{suffix}"),
            },
            _ => IsolatedPrimary::Sqlite(std::env::temp_dir().join(format!("os-notes-replicas-{suffix}.sqlite"))),
        }
    })
}

fn behind_an_unreadable_replica() -> Application {
    let (connection, primary, replica) = match primary_target() {
        IsolatedPrimary::Postgres { admin_url, database } => {
            let base = admin_url.rsplit_once('/').map_or(admin_url.as_str(), |(base, _)| base);
            (
                "postgres",
                format!("{base}/{database}"),
                format!("{base}/{database}_never_created"),
            )
        }
        IsolatedPrimary::Sqlite(path) => (
            "sqlite",
            format!("sqlite://{}?mode=rwc", path.display()),
            format!("sqlite://{}.missing?mode=ro", path.display()),
        ),
    };
    app::testing::shipping(app::shipped())
        .with_env("MODULES", "notes")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .with_env("DB_CONNECTION", connection)
        .with_env("DATABASE_URL", primary)
        .with_env("DB_READ_HOSTS", replica)
        .create()
}

async fn cleanup_isolated_primary(app: &Application) {
    match primary_target() {
        IsolatedPrimary::Sqlite(path) => {
            for ext in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
            }
        }
        IsolatedPrimary::Postgres { admin_url, database } => {
            if let Ok(connection) = app
                .resolve::<DatabaseManager>()
                .await
                .connect(ConnectionConfig::new(admin_url.clone()))
                && let Ok(observer) = connection.typed::<Postgres>()
            {
                let _ = observer
                    .query(AssertSqlSafe(format!(
                        "DROP DATABASE IF EXISTS {database} WITH (FORCE)"
                    )))
                    .statement()
                    .await;
            }
        }
    }
}

#[laravel::test(app = behind_an_unreadable_replica)]
async fn notes_reads_go_to_the_primary_database(app: Application) -> laravel::Result<()> {
    let outcome: laravel::Result<()> = async {
        app.command("migrate:fresh --force").await.assert_successful();
        turn_on().await?;
        let owner = support::user("primary@example.com").await?;
        let personal = space(&owner, "Personal").await?;
        let writer = agent(
            &owner,
            Client::ClaudeAi,
            "Claude laptop",
            &[(personal, &[notes::READ, notes::WRITE])],
        )
        .await?;

        let id = create(&app, &writer, personal, "Fresh note", "Written just now", &["nuevo"]).await;
        assert_eq!(
            ids(&succeed(&app, &writer, "search_notes", json!({ "query": "fresh" })).await),
            vec![id]
        );
        assert_eq!(
            succeed(&app, &writer, "get_note", json!({ "id": id })).await["note"]["version"],
            1
        );
        assert_eq!(
            succeed(&app, &writer, "list_note_tags", json!({})).await["tags"],
            json!(["nuevo"])
        );
        succeed(
            &app,
            &writer,
            "update_note",
            json!({ "space": personal.get(), "id": id, "expected_version": 1, "title": "Fresher" }),
        )
        .await;
        assert_eq!(
            succeed(&app, &writer, "get_note", json!({ "id": id })).await["note"]["title"],
            "Fresher"
        );

        let session = signed_in(&app, &owner).await;
        app.get("/notes")
            .with_cookies_from(&session)
            .await
            .assert_inertia()
            .has_count("notes", 1);
        app.get(format!("/notes/{id}"))
            .with_cookies_from(&session)
            .await
            .assert_inertia()
            .equals("note.title", "Fresher");
        let summary = serde_json::to_value(notes::pages::home(&owner, &app::modules::on_keys().await?).await?)?;
        assert_eq!(summary, json!({ "count": 1, "paused": false }));

        let within = store::Within::owner(&owner);
        assert_eq!(store::count(&within).await?, 1);

        Ok(())
    }
    .await;

    cleanup_isolated_primary(&app).await;
    outcome
}

#[laravel::test(app = notes_app)]
async fn concurrent_reads_never_mix_a_note_revision_with_another_revisions_tags(
    app: Application,
) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("snapshot@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, Client::ClaudeAi, "Writer", &[(personal, &[notes::WRITE])]).await?;
    let reader = agent(&owner, Client::Codex, "Reader", &[(personal, &[notes::READ])]).await?;
    let note_id = create(&app, &writer, personal, "revision1", "revision1", &["revision1"]).await;

    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let reader_done = std::sync::Arc::clone(&done);
    let reader_app = app.clone();
    let reader_token = reader.token.clone();
    let reader_task = tokio::spawn(async move {
        let mut observed = 0_usize;
        while !reader_done.load(std::sync::atomic::Ordering::Relaxed) || observed < 10 {
            let (_, got) = support::call_tool(&reader_app, &reader_token, "get_note", json!({ "id": note_id })).await;
            let note = &got["result"]["structuredContent"]["note"];
            let version = note["version"].as_i64().expect("version");
            let expected = format!("revision{version}");
            assert_eq!(note["title"], expected, "get_note mixed revision title");
            assert_eq!(note["body"], expected, "get_note mixed revision body");
            assert_eq!(note["tags"], json!([expected]), "get_note mixed revision tags");

            let (_, searched) =
                support::call_tool(&reader_app, &reader_token, "search_notes", json!({ "limit": 5 })).await;
            let listed = &searched["result"]["structuredContent"]["notes"][0];
            let listed_version = listed["version"].as_i64().expect("listed version");
            let listed_expected = format!("revision{listed_version}");
            assert_eq!(listed["title"], listed_expected, "search_notes mixed revision title");
            assert_eq!(
                listed["tags"],
                json!([listed_expected]),
                "search_notes mixed revision tags"
            );
            observed += 1;
            if observed >= 200 {
                break;
            }
        }
    });

    for next in 2..=25_i64 {
        let label = format!("revision{next}");
        succeed(
            &app,
            &writer,
            "update_note",
            json!({
                "space": personal.get(),
                "id": note_id,
                "expected_version": next - 1,
                "title": label,
                "body": label,
                "tags": [label],
            }),
        )
        .await;
    }
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    reader_task.await.expect("reader task completes without torn reads");

    Ok(())
}

fn field_errors(response: &TestResponse, field: &str) -> Vec<String> {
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

type NoteRow = (String, String, i64, Option<i64>, Option<i64>);

async fn note_row(id: i64) -> laravel::Result<Option<Value>> {
    let row: Option<NoteRow> = db::table("notes")
        .filter(col("id").eq(id))
        .select([
            "title",
            "body",
            "version",
            "created_by_connection_id",
            "edited_by_connection_id",
        ])
        .first()
        .await?;
    let tags: Vec<String> = db::table("note_tags")
        .filter(col("note_id").eq(id))
        .order_by("tag")
        .pluck("tag")
        .await?;
    Ok(row.map(|(title, body, version, created_by, edited_by)| {
        json!({
            "title": title,
            "body": body,
            "version": version,
            "created_by": created_by,
            "edited_by": edited_by,
            "tags": tags,
        })
    }))
}

async fn audit_count() -> laravel::Result<u64> {
    AuditEntry::query().count().await
}

#[laravel::test(app = notes_app)]
async fn people_create_edit_and_permanently_delete_their_notes_in_os(app: Application) -> laravel::Result<()> {
    let owner = support::user("writer@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let work = space(&owner, "Work").await?;
    let both: &[CapabilityKey] = &[notes::READ, notes::WRITE];
    let claude = agent(&owner, Client::ClaudeAi, "Claude Code", &[(personal, both)]).await?;
    turn_on().await?;
    let agent_note = create(
        &app,
        &claude,
        personal,
        "Café: proveedores",
        "# Tostadores\n\n- **Puerto Blest**",
        &["cafe"],
    )
    .await;
    let audited = audit_count().await?;

    app.post("/notes")
        .json(json!({ "space": personal.get(), "title": "Nope", "body": "" }))
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
    let session = signed_in(&app, &owner).await;

    let blank = app.get("/notes/new").with_cookies_from(&session).await;
    blank
        .assert_inertia()
        .component("Notes/New")
        .equals("space", personal.get())
        .equals("paused", false)
        .equals("tags", json!(["cafe"]))
        .has_count("spaces", 2);
    app.get(format!("/notes/new?space={}", work.get()))
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .equals("space", work.get());

    let created = app
        .post("/notes")
        .with_cookies_from(&session)
        .json(json!({
            "space": work.get(),
            "title": "  Ideas para el domingo ",
            "body": "## Brunch\n\n- [ ] Huevos benedictinos",
            "tags": ["Menu", "brunch", "menu"],
        }))
        .await;
    let mine: i64 = db::table("notes")
        .filter(col("user_id").eq(owner.id) & col("title").eq("Ideas para el domingo"))
        .value("id")
        .await?
        .expect("the note was created");
    created.assert_redirect_to(format!("/notes/{mine}"));
    assert_eq!(
        note_row(mine).await?,
        Some(json!({
            "title": "Ideas para el domingo",
            "body": "## Brunch\n\n- [ ] Huevos benedictinos",
            "version": 1,
            "created_by": null,
            "edited_by": null,
            "tags": ["brunch", "menu"],
        }))
    );
    app.get(format!("/notes/{mine}"))
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .equals("note.createdBy", json!({ "kind": "you" }))
        .equals("note.space", json!({ "id": work.get(), "name": "Work" }))
        .equals("note.version", 1)
        .equals("note.edited", false);
    app.get("/notes?query=benedictinos")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .has_count("notes", 1)
        .equals("notes.0.id", mine);

    let edited = app
        .patch(format!("/notes/{agent_note}"))
        .with_cookies_from(&session)
        .json(json!({
            "expected_version": 1,
            "title": "Café: proveedores 2027",
            "body": "# Tostadores\n\n- **Puerto Blest**\n- **Fuego**",
            "tags": ["compras"],
        }))
        .await;
    edited.assert_redirect_to(format!("/notes/{agent_note}"));
    assert_eq!(
        note_row(agent_note).await?,
        Some(json!({
            "title": "Café: proveedores 2027",
            "body": "# Tostadores\n\n- **Puerto Blest**\n- **Fuego**",
            "version": 2,
            "created_by": claude.connection_id,
            "edited_by": null,
            "tags": ["compras"],
        }))
    );
    let shown = app
        .get(format!("/notes/{agent_note}"))
        .with_cookies_from(&session)
        .await;
    shown
        .assert_inertia()
        .equals("note.version", 2)
        .equals("note.edited", true)
        .equals("note.editedBy", json!({ "kind": "you" }))
        .equals(
            "note.createdBy",
            json!({ "kind": "connection", "name": "Claude Code", "status": "active" }),
        );
    app.get("/notes?query=fuego")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .has_count("notes", 1)
        .equals("notes.0.id", agent_note);
    let read = succeed(&app, &claude, "get_note", json!({ "id": agent_note })).await;
    assert_eq!(read["note"]["edited_by"], "user");
    assert_eq!(read["note"]["created_by"], "this_connection");
    let audited = audited + 1;

    app.delete(format!("/notes/{mine}"))
        .with_cookies_from(&session)
        .json(json!({ "expected_version": 1 }))
        .await
        .assert_redirect_to("/notes");
    assert_eq!(note_row(mine).await?, None);
    app.get(format!("/notes/{mine}"))
        .with_cookies_from(&session)
        .await
        .assert_not_found();
    assert_eq!(note_count(&owner).await?, 1);
    assert_eq!(audit_count().await?, audited);

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn human_writes_refuse_invalid_input_and_write_nothing(app: Application) -> laravel::Result<()> {
    let owner = support::user("careful@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let gone = space(&owner, "Gone").await?;
    spaces::delete(owner.id, gone.get()).await?;
    let other = support::user("other@example.com").await?;
    let theirs = space(&other, "Theirs").await?;
    let note = user_note(&owner, personal, "Kept", "Original", &["keep"]).await?;
    turn_on().await?;
    let session = signed_in(&app, &owner).await;
    let long_body = "a".repeat(text::BODY_MAX_CHARS + 1);
    let seventeen: Vec<String> = (0..17).map(|index| format!("tag{index}")).collect();

    for (body, field, message) in [
        (
            json!({ "space": personal.get(), "title": "   ", "body": "" }),
            "title",
            "Give the note a non-blank title.",
        ),
        (
            json!({ "space": personal.get(), "title": "Big", "body": long_body }),
            "body",
            "Keep the body to 50000 characters or fewer.",
        ),
        (
            json!({ "space": personal.get(), "title": "Tagged", "body": "", "tags": ["two words"] }),
            "tags",
            "Tag `two words` isn't valid: use 1 to 32 letters, digits, hyphens, or underscores, with no spaces.",
        ),
        (
            json!({ "space": personal.get(), "title": "Tagged", "body": "", "tags": seventeen }),
            "tags",
            "Use at most 16 tags.",
        ),
        (
            json!({ "title": "Nowhere", "body": "" }),
            "space",
            "Choose one of your Spaces for this note.",
        ),
        (
            json!({ "space": gone.get(), "title": "Deleted Space", "body": "" }),
            "space",
            "Choose one of your Spaces for this note.",
        ),
        (
            json!({ "space": theirs.get(), "title": "Someone else's Space", "body": "" }),
            "space",
            "Choose one of your Spaces for this note.",
        ),
    ] {
        let refused = app.post("/notes").with_cookies_from(&session).json(body).await;
        refused.assert_unprocessable();
        assert_eq!(field_errors(&refused, field), vec![message.to_owned()]);
    }
    let both = app
        .post("/notes")
        .with_cookies_from(&session)
        .json(json!({ "space": theirs.get(), "title": "", "body": "" }))
        .await;
    both.assert_unprocessable();
    assert_eq!(field_errors(&both, "title").len(), 1);
    assert_eq!(field_errors(&both, "space").len(), 1);

    let before = note_row(note).await?;
    for changes in [
        json!({ "expected_version": 1, "title": "", "body": "x" }),
        json!({ "expected_version": 1, "title": "Ok", "body": "", "tags": ["bad tag"] }),
        json!({ "title": "No version", "body": "" }),
        json!({ "expected_version": 0, "title": "Zero", "body": "" }),
    ] {
        app.patch(format!("/notes/{note}"))
            .with_cookies_from(&session)
            .json(changes)
            .await
            .assert_unprocessable();
    }
    app.delete(format!("/notes/{note}"))
        .with_cookies_from(&session)
        .json(json!({}))
        .await
        .assert_unprocessable();
    assert_eq!(note_row(note).await?, before);
    assert_eq!(note_count(&owner).await?, 1);
    assert_eq!(note_count(&other).await?, 0);

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn stale_human_edits_and_deletes_answer_422_on_the_expected_version_and_change_nothing(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("racer@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let both: &[CapabilityKey] = &[notes::READ, notes::WRITE];
    let codex = agent(&owner, Client::Codex, "Codex", &[(personal, both)]).await?;
    turn_on().await?;
    let note = create(&app, &codex, personal, "Shared", "First", &[]).await;
    succeed(
        &app,
        &codex,
        "update_note",
        json!({ "space": personal.get(), "id": note, "expected_version": 1, "body": "Agent revision" }),
    )
    .await;
    let session = signed_in(&app, &owner).await;
    let agent_revision = note_row(note).await?;

    let stale = app
        .patch(format!("/notes/{note}"))
        .with_cookies_from(&session)
        .json(json!({ "expected_version": 1, "title": "Shared", "body": "My draft", "tags": [] }))
        .await;
    stale.assert_unprocessable();
    assert_eq!(
        field_errors(&stale, "expected_version"),
        vec!["This note changed while you were editing it.".to_owned()]
    );
    let stale_delete = app
        .delete(format!("/notes/{note}"))
        .with_cookies_from(&session)
        .json(json!({ "expected_version": 1 }))
        .await;
    stale_delete.assert_unprocessable();
    assert_eq!(
        field_errors(&stale_delete, "expected_version"),
        vec!["This note changed since you opened it. Check it, then delete it again.".to_owned()]
    );
    assert_eq!(note_row(note).await?, agent_revision);

    app.patch(format!("/notes/{note}"))
        .with_cookies_from(&session)
        .json(json!({ "expected_version": 2, "title": "Shared", "body": "My draft", "tags": [] }))
        .await
        .assert_redirect_to(format!("/notes/{note}"));
    assert_eq!(note_row(note).await?.map(|row| row["version"].clone()), Some(json!(3)));

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn people_cannot_edit_or_delete_another_users_notes(app: Application) -> laravel::Result<()> {
    let owner = support::user("owner@example.com").await?;
    let other = support::user("intruder@example.com").await?;
    let their_space = space(&owner, "Private").await?;
    let note = user_note(&owner, their_space, "Private plan", "Secret", &["private"]).await?;
    space(&other, "Mine").await?;
    turn_on().await?;
    let intruder = signed_in(&app, &other).await;
    let before = note_row(note).await?;

    for missing in [note, 0, 999_999_999] {
        let edit = app
            .patch(format!("/notes/{missing}"))
            .with_cookies_from(&intruder)
            .json(json!({ "expected_version": 1, "title": "Mine now", "body": "", "tags": [] }))
            .await;
        edit.assert_not_found();
        assert!(!edit.text().contains("Private plan"));
        app.delete(format!("/notes/{missing}"))
            .with_cookies_from(&intruder)
            .json(json!({ "expected_version": 1 }))
            .await
            .assert_not_found();
    }
    assert_eq!(note_row(note).await?, before);
    assert_eq!(note_count(&other).await?, 0);

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn human_writes_stop_with_409_while_notes_is_off_and_reads_keep_working(app: Application) -> laravel::Result<()> {
    let owner = support::user("paused@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let note = user_note(&owner, personal, "Readable", "Still here", &[]).await?;
    let session = signed_in(&app, &owner).await;
    let before = note_row(note).await?;

    let created = app
        .post("/notes")
        .with_cookies_from(&session)
        .json(json!({ "space": personal.get(), "title": "While off", "body": "" }))
        .await;
    created.assert_status(StatusCode::CONFLICT);
    app.patch(format!("/notes/{note}"))
        .with_cookies_from(&session)
        .json(json!({ "expected_version": 1, "title": "Changed", "body": "", "tags": [] }))
        .await
        .assert_status(StatusCode::CONFLICT);
    app.delete(format!("/notes/{note}"))
        .with_cookies_from(&session)
        .json(json!({ "expected_version": 1 }))
        .await
        .assert_status(StatusCode::CONFLICT);
    assert_eq!(note_row(note).await?, before);
    assert_eq!(note_count(&owner).await?, 1);

    app.get("/notes").with_cookies_from(&session).await.assert_ok();
    app.get(format!("/notes/{note}"))
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .equals("paused", true);
    app.get("/notes/new")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .component("Notes/New")
        .equals("paused", true);

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn human_writes_preserve_body_whitespace_and_support_partial_patches(app: Application) -> laravel::Result<()> {
    let owner = support::user("whitespace@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    turn_on().await?;
    let session = signed_in(&app, &owner).await;
    let indented = "    print(total)\n    print(tax)\n\n";

    app.post("/notes")
        .with_cookies_from(&session)
        .json(json!({
            "space": personal.get(),
            "title": "Indented code",
            "body": indented,
            "tags": ["python"],
        }))
        .await
        .assert_redirect();
    let note: i64 = db::table("notes")
        .filter(col("user_id").eq(owner.id) & col("title").eq("Indented code"))
        .value("id")
        .await?
        .expect("the note was created");
    assert_eq!(
        note_row(note)
            .await?
            .and_then(|row| row["body"].as_str().map(str::to_owned)),
        Some(indented.to_owned())
    );

    app.patch(format!("/notes/{note}"))
        .with_cookies_from(&session)
        .json(json!({
            "expected_version": 1,
            "title": "Renamed code",
        }))
        .await
        .assert_redirect_to(format!("/notes/{note}"));
    assert_eq!(
        note_row(note).await?,
        Some(json!({
            "title": "Renamed code",
            "body": indented,
            "version": 2,
            "created_by": null,
            "edited_by": null,
            "tags": ["python"],
        }))
    );

    let updated_indented = "    indent()\n\n";
    app.patch(format!("/notes/{note}"))
        .with_cookies_from(&session)
        .json(json!({
            "expected_version": 2,
            "body": updated_indented,
        }))
        .await
        .assert_redirect_to(format!("/notes/{note}"));
    assert_eq!(
        note_row(note).await?,
        Some(json!({
            "title": "Renamed code",
            "body": updated_indented,
            "version": 3,
            "created_by": null,
            "edited_by": null,
            "tags": ["python"],
        }))
    );

    app.patch(format!("/notes/{note}"))
        .with_cookies_from(&session)
        .json(json!({
            "expected_version": 3,
            "body": "",
        }))
        .await
        .assert_redirect_to(format!("/notes/{note}"));
    assert_eq!(
        note_row(note).await?,
        Some(json!({
            "title": "Renamed code",
            "body": "",
            "version": 4,
            "created_by": null,
            "edited_by": null,
            "tags": ["python"],
        }))
    );

    let empty = app
        .patch(format!("/notes/{note}"))
        .with_cookies_from(&session)
        .json(json!({ "expected_version": 4 }))
        .await;
    empty.assert_unprocessable();
    assert_eq!(
        field_errors(&empty, "title"),
        vec!["Change at least one field before saving.".to_owned()]
    );

    let blank_title = app
        .patch(format!("/notes/{note}"))
        .with_cookies_from(&session)
        .json(json!({ "expected_version": 4, "title": "   " }))
        .await;
    blank_title.assert_unprocessable();
    assert_eq!(
        field_errors(&blank_title, "title"),
        vec!["Give the note a non-blank title.".to_owned()]
    );
    assert_eq!(note_row(note).await?.map(|row| row["version"].clone()), Some(json!(4)));

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn submission_key_deduplicates_retried_creates_and_xhr_json_returns_spaces_and_id(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("idempotent@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let other = support::user("other-idempotent@example.com").await?;
    let other_space = space(&other, "Work").await?;
    turn_on().await?;
    let session = signed_in(&app, &owner).await;
    let other_session = signed_in(&app, &other).await;

    let spaces_json = app
        .get("/notes/new")
        .with_cookies_from(&session)
        .header("accept", "application/json")
        .header("x-requested-with", "XMLHttpRequest")
        .await;
    spaces_json.assert_ok();
    spaces_json.assert_header("cache-control", "private, no-store");
    assert_eq!(
        spaces_json.json(),
        json!({ "spaces": [{ "id": personal.get(), "name": "Personal" }] })
    );

    let first = app
        .post("/notes")
        .with_cookies_from(&session)
        .json(json!({
            "space": personal.get(),
            "title": "Saved once",
            "body": "Body",
            "tags": ["once"],
            "submission_key": "draft-retry-001",
        }))
        .await;
    let created_id: i64 = db::table("notes")
        .filter(col("user_id").eq(owner.id) & col("title").eq("Saved once"))
        .value("id")
        .await?
        .expect("the note was created");
    first.assert_redirect_to(format!("/notes/{created_id}"));

    let retry = app
        .post("/notes")
        .with_cookies_from(&session)
        .header("accept", "application/json")
        .header("x-requested-with", "XMLHttpRequest")
        .json(json!({
            "space": personal.get(),
            "title": "Saved once",
            "body": "Body",
            "tags": ["once"],
            "submission_key": "draft-retry-001",
        }))
        .await;
    retry.assert_ok();
    retry.assert_header("cache-control", "private, no-store");
    assert_eq!(retry.json(), json!({ "id": created_id }));
    assert_eq!(note_count(&owner).await?, 1);

    let edited_retry = app
        .post("/notes")
        .with_cookies_from(&session)
        .header("accept", "application/json")
        .header("x-requested-with", "XMLHttpRequest")
        .json(json!({
            "space": personal.get(),
            "title": "Corrected after 504",
            "body": "Body\n\nSecond paragraph.",
            "tags": ["corrected"],
            "submission_key": "draft-retry-001",
        }))
        .await;
    edited_retry.assert_ok();
    assert_eq!(edited_retry.json(), json!({ "id": created_id }));
    assert_eq!(note_count(&owner).await?, 1);
    assert_eq!(
        note_row(created_id).await?,
        Some(json!({
            "title": "Corrected after 504",
            "body": "Body\n\nSecond paragraph.",
            "version": 1,
            "created_by": null,
            "edited_by": null,
            "tags": ["corrected"],
        }))
    );

    let invalid_xhr = app
        .post("/notes")
        .with_cookies_from(&session)
        .header("accept", "application/json")
        .header("x-requested-with", "XMLHttpRequest")
        .json(json!({
            "space": personal.get(),
            "title": "   ",
            "body": "Body",
            "submission_key": "draft-invalid-002",
        }))
        .await;
    invalid_xhr.assert_unprocessable();
    assert_eq!(
        field_errors(&invalid_xhr, "title"),
        vec!["Give the note a non-blank title.".to_owned()]
    );

    let other_created = app
        .post("/notes")
        .with_cookies_from(&other_session)
        .header("accept", "application/json")
        .header("x-requested-with", "XMLHttpRequest")
        .json(json!({
            "space": other_space.get(),
            "title": "Same key different user",
            "body": "",
            "submission_key": "draft-retry-001",
        }))
        .await;
    other_created.assert_ok();
    assert_ne!(other_created.json()["id"].as_i64(), Some(created_id));
    assert_eq!(note_count(&other).await?, 1);

    Ok(())
}
