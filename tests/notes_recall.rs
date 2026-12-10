mod support;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::time::Duration;

use app::ai::testing::{FAKE_DIMENSIONS, FakeEmbeddings};
use app::ai::{AiError, EmbeddingsGateway};
use app::capabilities::CapabilityKey;
use app::clients::Client;
use app::connections::Issued;
use app::grants::{self, Change, GrantScope};
use app::models::{AuditEntry, Connection, GrantMode, Outcome, Reason, User};
use app::modules::notes::recall::{self, EmbedNote, Halt, Indexed};
use app::modules::notes::store::{self, Draft, InSpace, NoteId, Patch};
use app::modules::notes::text::{self, Body, Tags, Title};
use app::modules::notes::{self};
use app::modules::{self, Switch};
use app::spaces::{self, Saved, SpaceId, SpaceName};
use laravel::db::{self, col, values};
use laravel::http::client;
use laravel::model::update;
use laravel::queue;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Value, json};
use support::{call_tool, structured};

const VET_QUERY: &str = "dog rabies shot appointment";

fn recall_app() -> Application {
    app::testing::configure()
        .with_env("MODULES", "notes")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .create()
}

fn unreachable_queue_app() -> Application {
    app::testing::configure()
        .with_env("MODULES", "notes")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .with_env("QUEUE_CONNECTION", "redis")
        .with_env("REDIS_URL", "redis://127.0.0.1:1/0")
        .create()
}

fn install(app: &Application) -> Arc<FakeEmbeddings> {
    let fake = Arc::new(FakeEmbeddings::new());
    app.swap_as::<dyn EmbeddingsGateway>(fake.clone());
    fake
}

async fn space(owner: &User, name: &str) -> laravel::Result<SpaceId> {
    let parsed = SpaceName::parse(name).expect("a valid Space name");
    match spaces::create(owner.id, &parsed).await? {
        Saved::Saved(space) => Ok(SpaceId::new(space.id)),
        Saved::Duplicate(_) | Saved::Missing => panic!("the Space {name} should be new"),
    }
}

async fn agent(owner: &User, name: &str, reach: &[(SpaceId, &[CapabilityKey])]) -> laravel::Result<Issued> {
    let issued = support::connection(owner, Client::ClaudeAi, 30).await?;
    update!(Connection::query().filter(Connection::id.eq(issued.connection_id)) { name: name }).await?;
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

async fn direct_note(owner: &User, space: SpaceId, title: &str, body: &str) -> laravel::Result<i64> {
    let now = laravel::now().timestamp();
    db::table("notes")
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
        .await
}

async fn search(app: &Application, issued: &Issued, arguments: Value) -> Value {
    succeed(app, issued, "search_notes", arguments).await
}

fn ids(found: &Value) -> Vec<i64> {
    found["notes"]
        .as_array()
        .expect("search returns notes")
        .iter()
        .map(|note| note["id"].as_i64().expect("a note has an id"))
        .collect()
}

fn restart_text(response: &Value) -> String {
    assert_eq!(response["result"]["isError"], true, "{response}");
    assert_eq!(structured(response)["outcome"], "not_searched");
    assert_eq!(structured(response)["reason"], "invalid_input");
    response["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

#[derive(db::FromRow, Debug, Clone, PartialEq)]
struct Vector {
    profile_id: String,
    chunks: i64,
    embedding: Vec<u8>,
    updated_at: Timestamp,
}

async fn vectors(note_id: i64) -> laravel::Result<Vec<Vector>> {
    db::table("note_embeddings")
        .filter(col("note_id").eq(note_id))
        .select(["profile_id", "chunks", "embedding", "updated_at"])
        .order_by(col("profile_id").asc())
        .get()
        .await
}

async fn vectors_of_user(user_id: i64) -> laravel::Result<u64> {
    db::table("note_embeddings")
        .filter(col("user_id").eq(user_id))
        .count()
        .await
}

#[derive(db::FromRow, Debug)]
struct ScanState {
    last_attempted_note_id: i64,
    high_water_note_id: i64,
    retry_after: Option<Timestamp>,
}

async fn scan_state() -> laravel::Result<ScanState> {
    let profile = recall::Profile::current().await.expect("embeddings are configured");
    Ok(db::table("note_embedding_profiles")
        .filter(col("id").eq(profile.id.as_str()))
        .select(["last_attempted_note_id", "high_water_note_id", "retry_after"])
        .first()
        .await?
        .expect("the profile is recorded"))
}

#[laravel::test(app = recall_app)]
async fn agents_find_notes_by_meaning_across_languages(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let fake = install(&app);
    let owner = support::user("meaning@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;

    let spanish = create(
        &app,
        &writer,
        personal,
        "Veterinario de Luna",
        "Llevar a la perra a la consulta para la vacuna contra la rabia el jueves.",
        &["luna"],
    )
    .await;
    let portuguese = create(
        &app,
        &writer,
        personal,
        "Orçamento da viagem",
        "Despesas da viagem à praia em julho.",
        &[],
    )
    .await;
    let groceries = create(&app, &writer, personal, "Grocery list", "Oat milk and bread.", &[]).await;

    let stored = vectors(spanish).await?;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].chunks, 1);
    assert_eq!(stored[0].embedding.len(), FAKE_DIMENSIONS as usize * 4);
    assert_eq!(vectors(groceries).await?.len(), 1);

    let found = search(&app, &writer, json!({ "query": VET_QUERY })).await;
    assert_eq!(found["outcome"], "found");
    assert_eq!(found["ranking"], "hybrid");
    assert!(found.get("ranking_note").is_none(), "{found}");
    assert_eq!(ids(&found), vec![spanish]);
    assert_eq!(found["notes"][0]["title"], "Veterinario de Luna");
    assert_eq!(found["next_cursor"], Value::Null);

    let tagged = search(&app, &writer, json!({ "query": VET_QUERY, "tags": ["luna"] })).await;
    assert_eq!(ids(&tagged), vec![spanish]);

    let trip = search(&app, &writer, json!({ "query": "beach trip budget" })).await;
    assert_eq!(trip["ranking"], "hybrid");
    assert_eq!(ids(&trip), vec![portuguese]);

    let literal = search(&app, &writer, json!({ "query": "bread presupuesto" })).await;
    assert_eq!(literal["ranking"], "hybrid");
    assert_eq!(ids(&literal)[0], groceries);
    assert!(ids(&literal).contains(&portuguese));

    let queries: Vec<String> = fake.inputs().into_iter().flatten().collect();
    assert!(queries.contains(&VET_QUERY.to_owned()));

    Ok(())
}

#[laravel::test(app = recall_app)]
async fn searches_match_literal_words_when_openrouter_is_not_configured(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("unconfigured@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    let spanish = create(
        &app,
        &writer,
        personal,
        "Veterinario de Luna",
        "La vacuna de la perra es el jueves.",
        &[],
    )
    .await;
    assert!(vectors(spanish).await?.is_empty());

    let by_meaning = search(&app, &writer, json!({ "query": VET_QUERY })).await;
    assert_eq!(by_meaning["outcome"], "found");
    assert_eq!(by_meaning["ranking"], "keywords");
    assert_eq!(by_meaning["ranking_note"], recall::KEYWORDS_ONLY);
    assert!(ids(&by_meaning).is_empty());

    let literal = search(&app, &writer, json!({ "query": "perro vacuna" })).await;
    assert_eq!(literal["ranking"], "keywords");
    assert_eq!(ids(&literal), vec![spanish]);

    let response = call(&app, &writer, "search_notes", json!({ "query": "vacuna" })).await;
    let text = response["result"]["content"][0]["text"].as_str().unwrap_or_default();
    assert!(text.contains("best matches first"), "{text}");
    assert!(text.contains(recall::KEYWORDS_ONLY), "{text}");

    Ok(())
}

#[laravel::test(app = recall_app)]
async fn searches_fall_back_to_keywords_while_the_provider_fails(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let fake = install(&app);
    let owner = support::user("outage@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    let spanish = create(
        &app,
        &writer,
        personal,
        "Veterinario de Luna",
        "La vacuna de la perra es el jueves.",
        &[],
    )
    .await;
    assert_eq!(vectors(spanish).await?.len(), 1);

    for (failure, query) in [
        (AiError::Unavailable, "dog shot"),
        (AiError::RateLimited(Some(Duration::from_secs(30))), "dog appointment"),
        (AiError::Rejected, "puppy rabies"),
        (AiError::Malformed, "canine checkup"),
    ] {
        fake.fail_with(failure);
        let found = search(&app, &writer, json!({ "query": query })).await;
        assert_eq!(found["outcome"], "found", "{failure:?}");
        assert_eq!(found["ranking"], "keywords", "{failure:?}");
        assert_eq!(found["ranking_note"], recall::KEYWORDS_ONLY, "{failure:?}");
        assert!(ids(&found).is_empty(), "{failure:?}");
    }

    fake.recover();
    let recovered = search(&app, &writer, json!({ "query": "dog vaccine" })).await;
    assert_eq!(recovered["ranking"], "hybrid");
    assert_eq!(ids(&recovered), vec![spanish]);

    Ok(())
}

#[laravel::test(app = recall_app)]
async fn meaning_never_reaches_ungranted_spaces_or_other_users(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let fake = install(&app);
    let owner = support::user("isolated@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let work = space(&owner, "Work").await?;
    let vault = space(&owner, "Vault").await?;
    let reader = agent(
        &owner,
        "Claude laptop",
        &[
            (personal, &[notes::READ, notes::WRITE]),
            (work, &[notes::READ, notes::WRITE]),
        ],
    )
    .await?;

    let granted = create(
        &app,
        &reader,
        personal,
        "Veterinario",
        "La perra necesita la vacuna de la rabia.",
        &[],
    )
    .await;
    let at_work = create(&app, &reader, work, "Clinic", "Rabies shot for the office dog.", &[]).await;
    let closer = direct_note(&owner, vault, "Dog rabies shot appointment", VET_QUERY).await?;
    assert_eq!(recall::index(owner.id, closer).await.ok(), Some(Indexed::Stored));

    let stranger = support::user("stranger@example.com").await?;
    let theirs = space(&stranger, "Personal").await?;
    let foreign = direct_note(&stranger, theirs, "Dog rabies shot appointment", VET_QUERY).await?;
    assert_eq!(recall::index(stranger.id, foreign).await.ok(), Some(Indexed::Stored));

    let found = search(&app, &reader, json!({ "query": VET_QUERY })).await;
    assert_eq!(found["ranking"], "hybrid");
    let found_ids: BTreeSet<i64> = ids(&found).into_iter().collect();
    assert_eq!(found_ids, BTreeSet::from([granted, at_work]));

    let narrowed = search(&app, &reader, json!({ "query": VET_QUERY, "space": personal.get() })).await;
    assert_eq!(ids(&narrowed), vec![granted]);

    let ungranted = call(
        &app,
        &reader,
        "search_notes",
        json!({ "query": VET_QUERY, "space": vault.get() }),
    )
    .await;
    assert_eq!(structured(&ungranted)["reason"], "not_granted");

    let sent = fake.inputs();
    assert_eq!(sent.last(), Some(&vec![VET_QUERY.to_owned()]));

    Ok(())
}

#[laravel::test(app = recall_app)]
async fn editing_a_note_drops_its_old_meaning_at_once_and_indexes_the_new_one(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    install(&app);
    let owner = support::user("converge@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    let id = create(
        &app,
        &writer,
        personal,
        "Veterinario",
        "Vacuna de la perra contra la rabia.",
        &["casa"],
    )
    .await;
    assert_eq!(vectors(id).await?.len(), 1);
    assert_eq!(
        ids(&search(&app, &writer, json!({ "query": VET_QUERY })).await),
        vec![id]
    );

    let pending = queue::fake().only::<EmbedNote>();
    succeed(
        &app,
        &writer,
        "update_note",
        json!({ "space": personal.get(), "id": id, "expected_version": 1, "title": "Gastos", "body": "Presupuesto de gastos del mes." }),
    )
    .await;
    assert!(vectors(id).await?.is_empty());
    pending.assert_pushed_times::<EmbedNote>(1);
    pending.assert_pushed_where::<EmbedNote>(|job| job.note_id == id && job.user_id == owner.id);

    let stale = search(&app, &writer, json!({ "query": VET_QUERY })).await;
    assert!(ids(&stale).is_empty(), "{stale}");
    drop(pending);

    app.job(EmbedNote {
        user_id: owner.id,
        note_id: id,
    })
    .await
    .assert_succeeded();
    assert_eq!(vectors(id).await?.len(), 1);

    let budget = search(&app, &writer, json!({ "query": "monthly budget expenses" })).await;
    assert_eq!(budget["ranking"], "hybrid");
    assert_eq!(ids(&budget), vec![id]);
    let old = search(&app, &writer, json!({ "query": VET_QUERY })).await;
    assert_eq!(old["ranking"], "hybrid");
    assert!(ids(&old).is_empty(), "{old}");

    Ok(())
}

#[laravel::test(app = recall_app)]
async fn tag_only_edits_and_identical_replays_keep_meaning(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    install(&app);
    let owner = support::user("replay@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    let id = create(&app, &writer, personal, "Veterinario", "Vacuna de la perra.", &["casa"]).await;
    let before = vectors(id).await?;
    assert_eq!(before.len(), 1);

    let pending = queue::fake().only::<EmbedNote>();
    succeed(
        &app,
        &writer,
        "update_note",
        json!({ "space": personal.get(), "id": id, "expected_version": 1, "tags": ["casa", "luna"] }),
    )
    .await;
    assert_eq!(vectors(id).await?, before);
    pending.assert_nothing_pushed();

    let found_space = spaces::find(owner.id, personal.get()).await?.expect("the Space exists");
    let place = InSpace::owned(&found_space);
    let draft = |body: &str, tags: &[&str]| Draft {
        title: Title::parse("Recordatorio").expect("valid title"),
        body: Body::parse(body).expect("valid body"),
        tags: Tags::parse(tags).expect("valid tags"),
    };

    let first = store::create_once(&place, &draft("La perra tiene cita.", &[]), Some("form-1")).await?;
    pending.assert_pushed_times::<EmbedNote>(1);
    recall::index(owner.id, first.id.get()).await.ok();
    let indexed = vectors(first.id.get()).await?;
    assert_eq!(indexed.len(), 1);

    let replay = store::create_once(&place, &draft("La perra tiene cita.", &[]), Some("form-1")).await?;
    assert_eq!(replay.id, first.id);
    pending.assert_pushed_times::<EmbedNote>(1);
    assert_eq!(vectors(first.id.get()).await?, indexed);

    let retagged = store::create_once(&place, &draft("La perra tiene cita.", &["luna"]), Some("form-1")).await?;
    assert_eq!(retagged.id, first.id);
    pending.assert_pushed_times::<EmbedNote>(1);
    assert_eq!(vectors(first.id.get()).await?, indexed);

    let rewritten = store::create_once(&place, &draft("Presupuesto del mes.", &["luna"]), Some("form-1")).await?;
    assert_eq!(rewritten.id, first.id);
    assert_eq!(rewritten.version, 1);
    assert!(vectors(first.id.get()).await?.is_empty());
    pending.assert_pushed_times::<EmbedNote>(2);

    Ok(())
}

#[laravel::test(app = recall_app)]
async fn late_results_for_notes_that_changed_meanwhile_are_discarded(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let fake = install(&app);
    let owner = support::user("late@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    let pending = queue::fake().only::<EmbedNote>();
    let id = create(&app, &writer, personal, "Veterinario", "Vacuna de la perra.", &[]).await;
    let moved = create(&app, &writer, personal, "Gastos", "Presupuesto.", &[]).await;
    drop(pending);

    let owner_id = owner.id;
    fake.before_answer(move || async move {
        db::table("notes")
            .filter(col("user_id").eq(owner_id) & col("id").eq(id))
            .update(values! {
                body: "Presupuesto de gastos.",
                search_key: text::search_key("Veterinario", "Presupuesto de gastos."),
            })
            .await
            .expect("the note changes while its meaning is computed");
    });
    assert_eq!(recall::index(owner.id, id).await.ok(), Some(Indexed::Stale));
    assert!(vectors(id).await?.is_empty());

    fake.before_answer(move || async move {
        modules::turn(notes::KEY, Switch::Off)
            .await
            .expect("Notes turns off while a meaning is computed");
    });
    assert_eq!(recall::index(owner.id, moved).await.ok(), Some(Indexed::Paused));
    assert!(vectors(moved).await?.is_empty());

    turn_on().await?;
    assert_eq!(recall::index(owner.id, id).await.ok(), Some(Indexed::Stored));
    assert_eq!(recall::index(owner.id, id).await.ok(), Some(Indexed::Current));

    Ok(())
}

#[laravel::test(app = recall_app)]
async fn deleting_notes_spaces_and_users_removes_their_meaning(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    install(&app);
    let owner = support::user("cascade@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let work = space(&owner, "Work").await?;
    let writer = agent(
        &owner,
        "Claude laptop",
        &[
            (personal, &[notes::READ, notes::WRITE]),
            (work, &[notes::READ, notes::WRITE]),
        ],
    )
    .await?;
    let deleted = create(&app, &writer, personal, "Perra", "Vacuna.", &[]).await;
    let kept = create(&app, &writer, personal, "Gastos", "Presupuesto.", &[]).await;
    let in_work = create(&app, &writer, work, "Clinic", "Dog shot.", &[]).await;
    assert_eq!(vectors_of_user(owner.id).await?, 3);

    succeed(
        &app,
        &writer,
        "delete_note",
        json!({ "space": personal.get(), "id": deleted, "expected_version": 1 }),
    )
    .await;
    assert!(vectors(deleted).await?.is_empty());

    assert!(spaces::delete(owner.id, work.get()).await?);
    assert!(vectors(in_work).await?.is_empty());
    assert_eq!(vectors(kept).await?.len(), 1);

    db::table("users").filter(col("id").eq(owner.id)).delete().await?;
    assert_eq!(vectors_of_user(owner.id).await?, 0);

    Ok(())
}

#[laravel::test(app = recall_app)]
async fn switching_models_ignores_old_vectors_until_notes_are_indexed_again(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    install(&app);
    let owner = support::user("switch@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    let id = create(&app, &writer, personal, "Veterinario", "Vacuna de la perra.", &[]).await;
    assert_eq!(vectors(id).await?.len(), 1);

    let switched = Arc::new(FakeEmbeddings::new().with_model("concepts-v2"));
    app.swap_as::<dyn EmbeddingsGateway>(switched.clone());

    let before = search(&app, &writer, json!({ "query": VET_QUERY })).await;
    assert_eq!(before["ranking"], "keywords");
    assert!(ids(&before).is_empty());
    assert_eq!(switched.calls(), 0);

    let swept = recall::sweep(10).await?;
    assert_eq!(swept.indexed, 1);
    assert_eq!(switched.calls(), 1);
    let stored = vectors(id).await?;
    assert_eq!(stored.len(), 2);
    assert_ne!(stored[0].profile_id, stored[1].profile_id);

    let after = search(&app, &writer, json!({ "query": VET_QUERY })).await;
    assert_eq!(after["ranking"], "hybrid");
    assert_eq!(ids(&after), vec![id]);

    Ok(())
}

#[laravel::test(app = recall_app)]
async fn paused_notes_drop_index_jobs_and_skip_sweeps(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let fake = install(&app);
    let owner = support::user("paused@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    let pending = queue::fake().only::<EmbedNote>();
    let id = create(&app, &writer, personal, "Veterinario", "Vacuna de la perra.", &[]).await;
    drop(pending);
    let calls = fake.calls();

    modules::turn(notes::KEY, Switch::Off).await?;
    app.job(EmbedNote {
        user_id: owner.id,
        note_id: id,
    })
    .await
    .assert_deleted();
    assert_eq!(recall::sweep(10).await?.halted, Some(Halt::Paused));
    app.command("notes:embed-stale")
        .await
        .assert_successful()
        .assert_error_output_contains("Notes is turned off");
    assert!(vectors(id).await?.is_empty());
    assert_eq!(fake.calls(), calls);

    turn_on().await?;
    app.command("notes:embed-stale --limit 5")
        .await
        .assert_successful()
        .assert_error_output_contains("Indexed 1 notes");
    assert_eq!(vectors(id).await?.len(), 1);

    Ok(())
}

#[laravel::test(app = unreachable_queue_app)]
async fn writes_succeed_when_the_queue_is_unreachable(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    install(&app);
    let owner = support::user("queue@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;

    let id = create(&app, &writer, personal, "Veterinario", "Vacuna de la perra.", &[]).await;
    let updated = succeed(
        &app,
        &writer,
        "update_note",
        json!({ "space": personal.get(), "id": id, "expected_version": 1, "body": "Presupuesto." }),
    )
    .await;
    assert_eq!(updated["note"]["version"], 2);
    assert!(vectors(id).await?.is_empty());
    let note = succeed(&app, &writer, "get_note", json!({ "id": id })).await;
    assert_eq!(note["note"]["body"], "Presupuesto.");

    Ok(())
}

#[laravel::test(app = recall_app)]
async fn sweeps_move_past_notes_the_provider_rejects_and_wait_out_rate_limits(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let fake = install(&app);
    let owner = support::user("sweep@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    let pending = queue::fake().only::<EmbedNote>();
    let first = create(&app, &writer, personal, "Perra", "Vacuna de la perra.", &[]).await;
    let poisoned = create(&app, &writer, personal, "Poison", "poison pill", &[]).await;
    let last = create(&app, &writer, personal, "Gastos", "Presupuesto.", &[]).await;
    fake.reject_inputs_containing("poison");

    let partial = recall::sweep(1).await?;
    assert_eq!((partial.indexed, partial.skipped, partial.halted), (1, 0, None));
    let state = scan_state().await?;
    assert_eq!(state.last_attempted_note_id, first);
    assert!(state.high_water_note_id >= last);

    let rest = recall::sweep(10).await?;
    assert_eq!((rest.indexed, rest.skipped, rest.halted), (1, 1, None));
    assert_eq!(vectors(first).await?.len(), 1);
    assert!(vectors(poisoned).await?.is_empty());
    assert_eq!(vectors(last).await?.len(), 1);
    let state = scan_state().await?;
    assert_eq!(state.last_attempted_note_id, state.high_water_note_id);

    let again = recall::sweep(10).await?;
    assert_eq!((again.indexed, again.skipped), (0, 1));

    let fresh = create(&app, &writer, personal, "Clinic", "Dog shot.", &[]).await;
    drop(pending);
    fake.fail_with(AiError::RateLimited(Some(Duration::from_secs(120))));
    let limited = recall::sweep(10).await?;
    assert_eq!(limited.halted, Some(Halt::CoolingDown));
    assert!(scan_state().await?.retry_after.is_some());
    let calls = fake.calls();
    assert_eq!(recall::sweep(10).await?.halted, Some(Halt::CoolingDown));
    assert_eq!(fake.calls(), calls);

    app.travel(3.minutes());
    fake.recover();
    let resumed = recall::sweep(10).await?;
    assert_eq!(resumed.halted, None);
    assert_eq!(resumed.indexed, 1);
    assert_eq!(vectors(fresh).await?.len(), 1);

    Ok(())
}

#[laravel::test(app = recall_app)]
async fn quote_only_queries_and_unindexed_scopes_never_call_the_provider(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let fake = install(&app);
    let owner = support::user("shortcut@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    let pending = queue::fake().only::<EmbedNote>();
    let unindexed = create(&app, &writer, personal, "Veterinario", "Vacuna de la perra.", &["casa"]).await;
    let calls = fake.calls();

    let empty_scope = search(&app, &writer, json!({ "query": VET_QUERY })).await;
    assert_eq!(empty_scope["ranking"], "keywords");
    assert_eq!(empty_scope["ranking_note"], recall::KEYWORDS_ONLY);
    assert_eq!(fake.calls(), calls);

    drop(pending);
    let indexed = create(&app, &writer, personal, "Clinic", "Dog shot.", &["trabajo"]).await;
    let calls = fake.calls();

    let quoted = search(&app, &writer, json!({ "query": "\"vacuna de la perra\"" })).await;
    assert_eq!(quoted["ranking"], "newest");
    assert!(quoted.get("ranking_note").is_none());
    assert_eq!(ids(&quoted), vec![unindexed]);

    let unindexed_tag = search(&app, &writer, json!({ "query": VET_QUERY, "tags": ["casa"] })).await;
    assert_eq!(unindexed_tag["ranking"], "keywords");

    let browse = search(&app, &writer, json!({})).await;
    assert_eq!(browse["ranking"], "newest");
    assert_eq!(ids(&browse), vec![indexed, unindexed]);
    assert_eq!(fake.calls(), calls);

    Ok(())
}

#[laravel::test(app = recall_app)]
async fn ranked_pages_are_disjoint_and_reuse_the_cached_query_meaning(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let fake = install(&app);
    let owner = support::user("pages@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    let mut created = BTreeSet::new();
    for (title, body) in [
        ("Perra", "La perra necesita la vacuna."),
        ("Cão", "O cão tem consulta no veterinário."),
        ("Dog", "The dog needs a rabies shot."),
        ("Puppy", "Puppy vet appointment."),
        ("Perros", "Cita del veterinario para los perros."),
    ] {
        created.insert(create(&app, &writer, personal, title, body, &[]).await);
    }
    create(&app, &writer, personal, "Gastos", "Presupuesto del mes.", &[]).await;
    let calls = fake.calls();

    let first = search(&app, &writer, json!({ "query": VET_QUERY, "limit": 2 })).await;
    assert_eq!(first["ranking"], "hybrid");
    assert_eq!(fake.calls(), calls + 1);
    let cursor = first["next_cursor"].as_str().expect("more pages").to_owned();
    assert!(cursor.starts_with("r."), "{cursor}");

    let second = search(
        &app,
        &writer,
        json!({ "query": VET_QUERY, "limit": 2, "cursor": cursor }),
    )
    .await;
    assert_eq!(second["ranking"], "hybrid");
    let cursor = second["next_cursor"].as_str().expect("a third page").to_owned();
    let third = search(
        &app,
        &writer,
        json!({ "query": VET_QUERY, "limit": 2, "cursor": cursor }),
    )
    .await;
    assert_eq!(third["next_cursor"], Value::Null);
    assert_eq!(fake.calls(), calls + 1);

    let mut seen = Vec::new();
    for page in [&first, &second, &third] {
        seen.extend(ids(page));
    }
    assert_eq!(seen.len(), 5);
    assert_eq!(seen.iter().copied().collect::<BTreeSet<_>>(), created);

    let browse = search(&app, &writer, json!({ "limit": 2 })).await;
    let keyset = browse["next_cursor"].as_str().expect("more notes").to_owned();
    let (micros, id) = keyset.split_once('.').expect("a keyset cursor");
    assert!(micros.bytes().all(|byte| byte.is_ascii_digit()) && id.bytes().all(|byte| byte.is_ascii_digit()));
    let next = search(&app, &writer, json!({ "limit": 2, "cursor": keyset })).await;
    assert_eq!(next["ranking"], "newest");
    assert_eq!(ids(&next).len(), 2);

    Ok(())
}

#[laravel::test(app = recall_app)]
async fn ranked_cursors_ask_to_restart_when_their_search_no_longer_holds(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let fake = install(&app);
    let owner = support::user("cursor@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let work = space(&owner, "Work").await?;
    let reach: &[(SpaceId, &[CapabilityKey])] = &[
        (personal, &[notes::READ, notes::WRITE]),
        (work, &[notes::READ, notes::WRITE]),
    ];
    let writer = agent(&owner, "Claude laptop", reach).await?;
    let twin = agent(&owner, "Codex desktop", reach).await?;
    for (space, title, body) in [
        (personal, "Perra", "La perra necesita la vacuna."),
        (personal, "Dog", "The dog needs a rabies shot."),
        (work, "Puppy", "Puppy vet appointment."),
    ] {
        create(&app, &writer, space, title, body, &[]).await;
    }

    let first = search(&app, &writer, json!({ "query": VET_QUERY, "limit": 1 })).await;
    let cursor = first["next_cursor"].as_str().expect("more pages").to_owned();

    let mut tampered = cursor.clone().into_bytes();
    let last = tampered.len() - 2;
    tampered[last] = if tampered[last] == b'A' { b'B' } else { b'A' };
    let tampered = String::from_utf8(tampered).expect("ascii");
    for (who, arguments) in [
        (&writer, json!({ "query": VET_QUERY, "limit": 1, "cursor": tampered })),
        (&twin, json!({ "query": VET_QUERY, "limit": 1, "cursor": cursor })),
        (&writer, json!({ "query": "dog shot", "limit": 1, "cursor": cursor })),
        (
            &writer,
            json!({ "query": VET_QUERY, "tags": ["casa"], "limit": 1, "cursor": cursor }),
        ),
        (
            &writer,
            json!({ "query": VET_QUERY, "space": personal.get(), "limit": 1, "cursor": cursor }),
        ),
        (&writer, json!({ "limit": 1, "cursor": cursor })),
        (
            &writer,
            json!({ "query": VET_QUERY, "limit": 1, "cursor": "1765000000000000.4" }),
        ),
    ] {
        let response = call(&app, who, "search_notes", arguments.clone()).await;
        let text = restart_text(&response);
        assert!(
            text.contains("Restart this search without cursor."),
            "{arguments} {text}"
        );
    }

    let valid = call(
        &app,
        &writer,
        "search_notes",
        json!({ "query": VET_QUERY, "limit": 1, "cursor": cursor }),
    )
    .await;
    assert_eq!(valid["result"]["isError"], false, "{valid}");

    laravel::cache::flush().await?;
    restart_text(
        &call(
            &app,
            &writer,
            "search_notes",
            json!({ "query": VET_QUERY, "limit": 1, "cursor": cursor }),
        )
        .await,
    );

    let refreshed = search(&app, &writer, json!({ "query": VET_QUERY, "limit": 1 })).await;
    let cursor = refreshed["next_cursor"].as_str().expect("more pages").to_owned();
    assert_eq!(
        grants::clear_space(owner.id, writer.connection_id, work).await?,
        Change::Applied
    );
    restart_text(
        &call(
            &app,
            &writer,
            "search_notes",
            json!({ "query": VET_QUERY, "limit": 1, "cursor": cursor }),
        )
        .await,
    );

    fake.fail_with(AiError::Unavailable);
    let keywords = search(&app, &writer, json!({ "query": "la perra dog", "limit": 1 })).await;
    assert_eq!(keywords["ranking"], "keywords");
    let cursor = keywords["next_cursor"]
        .as_str()
        .expect("more literal matches")
        .to_owned();
    fake.recover();
    let continued = search(
        &app,
        &writer,
        json!({ "query": "la perra dog", "limit": 1, "cursor": cursor }),
    )
    .await;
    assert_eq!(continued["ranking"], "keywords");
    assert_eq!(continued["ranking_note"], recall::KEYWORDS_ONLY);
    assert_ne!(ids(&continued), ids(&keywords));

    Ok(())
}

#[test]
fn long_notes_split_into_overlapping_titled_passages_on_character_boundaries() {
    let body: String = "ñandú é ".repeat(8_000);
    let passages = recall::passages("Título", &body);
    assert!(passages.iter().all(|passage| passage.starts_with("Título\n\n")));
    assert!(
        passages
            .iter()
            .all(|passage| passage.chars().count() <= "Título\n\n".chars().count() + recall::PASSAGE_CHARS)
    );
    let step = recall::PASSAGE_CHARS - recall::PASSAGE_OVERLAP_CHARS;
    let expected = (recall::COVERED_CHARS - recall::PASSAGE_OVERLAP_CHARS).div_ceil(step);
    assert_eq!(passages.len(), expected);

    let first: Vec<char> = passages[0].chars().collect();
    let second: Vec<char> = passages[1].chars().collect();
    let prefix = "Título\n\n".chars().count();
    let tail: String = first[first.len() - 50..].iter().collect();
    let head: String = second[prefix..].iter().collect();
    assert!(head.contains(tail.trim()), "passages overlap");

    assert_eq!(recall::passages("Solo título", "   \n"), vec!["Solo título".to_owned()]);
    assert_eq!(
        recall::passages("Corta", "Una nota."),
        vec!["Corta\n\nUna nota.".to_owned()]
    );

    let packed = recall::pack(&[vec![1.0, -0.5], vec![0.25, 0.0]]);
    assert_eq!(packed.len(), 16);
    assert_eq!(recall::unpack(&packed), Some(vec![1.0, -0.5, 0.25, 0.0]));
    assert_eq!(recall::unpack(&packed[..15]), None);
    assert_eq!(recall::unpack(&f32::INFINITY.to_le_bytes()), None);
}

#[laravel::test(app = recall_app)]
async fn refine_regressions_cover_width_lock_cursors_filters_sweeps_moves_and_distinct_words(
    app: Application,
) -> laravel::Result<()> {
    turn_on().await?;
    app.freeze_time();
    let owner = support::user("regressions@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let work = space(&owner, "Work").await?;
    let both: &[CapabilityKey] = &[notes::READ, notes::WRITE];
    let writer = agent(&owner, "Claude laptop", &[(personal, both), (work, both)]).await?;

    let one_word = create(&app, &writer, personal, "Solo", "dog", &[]).await;
    let two_words = create(&app, &writer, personal, "Pareja", "cat bird", &[]).await;
    let repeated = search(&app, &writer, json!({ "query": "dog dog dog cat bird" })).await;
    assert_eq!(ids(&repeated), vec![two_words, one_word]);

    let fake = install(&app);
    let p1 = create(&app, &writer, personal, "Primera", "La perra necesita la vacuna.", &[]).await;
    let p2 = create(
        &app,
        &writer,
        personal,
        "Segunda",
        "Vacuna de rabia para el perro.",
        &[],
    )
    .await;
    let p3 = store::create(
        &InSpace::owned(&spaces::find(owner.id, personal.get()).await?.expect("space")),
        &Draft {
            title: Title::parse("Tercera").expect("valid"),
            body: Body::parse("Turno con el veterinario para la perra.").expect("valid"),
            tags: Tags::default(),
        },
    )
    .await?
    .id
    .get();
    db::table("note_embeddings")
        .filter(col("user_id").eq(owner.id) & col("note_id").eq(p3))
        .delete()
        .await?;

    let page1 = search(&app, &writer, json!({ "query": VET_QUERY, "limit": 1 })).await;
    let cursor1 = page1["next_cursor"].as_str().expect("next page").to_owned();
    assert_eq!(recall::index(owner.id, p3).await.expect("index"), Indexed::Stored);
    let page2 = search(
        &app,
        &writer,
        json!({ "query": VET_QUERY, "limit": 1, "cursor": cursor1 }),
    )
    .await;
    assert_ne!(ids(&page1), ids(&page2));

    app.travel(laravel::time::ToSpan::minutes(16));
    let _fresh = search(&app, &writer, json!({ "query": VET_QUERY, "limit": 1 })).await;
    restart_text(
        &call(
            &app,
            &writer,
            "search_notes",
            json!({ "query": VET_QUERY, "limit": 1, "cursor": cursor1 }),
        )
        .await,
    );

    let filtered_id = create(
        &app,
        &writer,
        personal,
        "Plan",
        "plan de verano con detalles de verano",
        &["active"],
    )
    .await;
    let edit_owner = owner.id;
    let edit_space = spaces::find(owner.id, personal.get()).await?.expect("space");
    let edited_once = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&edited_once);
    fake.before_answer(move || {
        let space = edit_space.clone();
        let flag = Arc::clone(&flag);
        async move {
            if !flag.swap(true, AtomicOrdering::SeqCst) {
                let _ = store::update(
                    &InSpace::owned(&space),
                    NoteId::parse(filtered_id).expect("id"),
                    1,
                    &Patch {
                        title: None,
                        body: Some(Body::parse("presupuesto del mes").expect("valid")),
                        tags: Some(Tags::parse(&["archived".to_owned()]).expect("valid")),
                    },
                )
                .await;
                let _ = edit_owner;
            }
        }
    });
    let filtered = search(
        &app,
        &writer,
        json!({ "query": "\"plan de verano\" verano", "tags": ["active"] }),
    )
    .await;
    assert!(ids(&filtered).is_empty(), "{filtered}");
    fake.before_answer(|| async {});

    let slow_a = create(&app, &writer, personal, "Slow A", "Texto uno.", &[]).await;
    let fast_b = create(&app, &writer, personal, "Fast B", "Texto dos.", &[]).await;
    db::table("note_embeddings")
        .filter(col("user_id").eq(owner.id) & col("note_id").is_in(vec![slow_a, fast_b]))
        .delete()
        .await?;
    fake.fail_with(AiError::Unavailable);
    let first_sweep = recall::sweep(10).await?;
    assert_eq!(first_sweep.halted, Some(Halt::CoolingDown));
    app.travel(laravel::time::ToSpan::minutes(2));
    fake.recover();
    let second_sweep = recall::sweep(10).await?;
    assert!(second_sweep.indexed >= 1);
    assert!(
        db::table("note_embeddings")
            .filter(col("user_id").eq(owner.id) & col("note_id").eq(fast_b))
            .count()
            .await?
            > 0
    );

    let personal_space = spaces::find(owner.id, personal.get()).await?.expect("personal");
    let work_space = spaces::find(owner.id, work.get()).await?.expect("work");
    let draft = Draft {
        title: Title::parse("Movida").expect("valid"),
        body: Body::parse("Vacuna anual de la perra.").expect("valid"),
        tags: Tags::default(),
    };
    let moved = store::create_once(&InSpace::owned(&personal_space), &draft, Some("move-key-1")).await?;
    db::table("note_embeddings")
        .filter(col("user_id").eq(owner.id) & col("note_id").eq(moved.id.get()))
        .delete()
        .await?;
    let moved_once = Arc::new(AtomicBool::new(false));
    let move_flag = Arc::clone(&moved_once);
    let move_draft = draft.clone();
    fake.before_answer(move || {
        let work_space = work_space.clone();
        let move_flag = Arc::clone(&move_flag);
        let move_draft = move_draft.clone();
        async move {
            if !move_flag.swap(true, AtomicOrdering::SeqCst) {
                let _ = store::create_once(&InSpace::owned(&work_space), &move_draft, Some("move-key-1")).await;
            }
        }
    });
    assert_eq!(
        recall::index(owner.id, moved.id.get()).await.expect("index"),
        Indexed::Stored
    );
    fake.before_answer(|| async {});

    let padding = "Texto general de archivo. ".repeat(108);
    let long_id = create(
        &app,
        &writer,
        personal,
        "Bitacora larga",
        &format!("{padding}\n\nLlevar a la perra al veterinario para la vacuna."),
        &[],
    )
    .await;
    let long_hit = search(&app, &writer, json!({ "query": VET_QUERY })).await;
    let long_note = long_hit["notes"]
        .as_array()
        .and_then(|notes| notes.iter().find(|note| note["id"].as_i64() == Some(long_id)))
        .expect("long note matched");
    assert!(
        long_note["excerpt"]
            .as_str()
            .is_some_and(|excerpt| excerpt.contains("veterinario")),
        "{long_note}"
    );

    let _ = (p1, p2);
    Ok(())
}

fn native_openrouter_app() -> Application {
    app::testing::configure()
        .with_env("MODULES", "notes")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .with_env("OPENROUTER_API_KEY", "sk-or-v1-native-dims")
        .with_env("AI_EMBEDDINGS_MODEL", "baai/bge-m3")
        .create()
}

fn discard_cache_app() -> Application {
    app::testing::configure()
        .with_env("MODULES", "notes")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .with_env("CACHE_STORE", "discard")
        .create()
}

#[laravel::test(app = native_openrouter_app)]
async fn native_profile_locks_dimensions_after_first_write(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("native-dims@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let space_row = spaces::find(owner.id, personal.get()).await?.expect("space");
    let reader = agent(&owner, "Claude laptop", &[(personal, &[notes::READ])]).await?;

    let _http = client::fake().with(
        "openrouter.ai/*",
        client::sequence()
            .push(client::response().status(200).json(json!({
                "model": "baai/bge-m3",
                "data": [{ "index": 0, "embedding": [1.0, 0.0, 0.0, 0.0] }]
            })))
            .push(client::response().status(200).json(json!({
                "model": "baai/bge-m3",
                "data": [{ "index": 0, "embedding": [1.0, 0.0, 0.0] }]
            })))
            .push(client::response().status(200).json(json!({
                "model": "baai/bge-m3",
                "data": [{ "index": 0, "embedding": [1.0, 0.0, 0.0] }]
            })))
            .push(client::response().status(200).json(json!({
                "model": "baai/bge-m3",
                "data": [{ "index": 0, "embedding": [1.0, 0.0, 0.0] }]
            })))
            .push(client::response().status(200).json(json!({
                "model": "baai/bge-m3",
                "data": [{ "index": 0, "embedding": [1.0, 0.0, 0.0, 0.0] }]
            }))),
    );
    let first = store::create(
        &InSpace::owned(&space_row),
        &Draft {
            title: Title::parse("Cuatro").expect("valid"),
            body: Body::parse("Uno.").expect("valid"),
            tags: Tags::default(),
        },
    )
    .await?;
    assert_eq!(
        db::table("note_embeddings")
            .filter(col("user_id").eq(owner.id) & col("note_id").eq(first.id.get()))
            .count()
            .await?,
        1
    );
    let profile = recall::Profile::current().await.expect("profile");
    let locked: Option<i64> = db::table("note_embedding_profiles")
        .filter(col("id").eq(profile.id.as_str()))
        .value("dimensions")
        .await?;
    assert_eq!(locked, Some(4));

    let second = store::create(
        &InSpace::owned(&space_row),
        &Draft {
            title: Title::parse("Tres").expect("valid"),
            body: Body::parse("Dos.").expect("valid"),
            tags: Tags::default(),
        },
    )
    .await?;
    assert_eq!(
        db::table("note_embeddings")
            .filter(col("user_id").eq(owner.id) & col("note_id").eq(second.id.get()))
            .count()
            .await?,
        0
    );
    assert!(matches!(
        recall::index(owner.id, second.id.get()).await,
        Err(recall::IndexFailure::Ai(AiError::Malformed))
    ));

    let fallback = search(&app, &reader, json!({ "query": "meaning mismatch check" })).await;
    assert_eq!(fallback["ranking"], "keywords", "{fallback}");

    let recovered = search(&app, &reader, json!({ "query": "meaning mismatch check" })).await;
    assert_eq!(recovered["ranking"], "hybrid", "{recovered}");
    assert_eq!(ids(&recovered), vec![first.id.get()]);

    Ok(())
}

#[laravel::test(app = native_openrouter_app)]
async fn notes_index_and_recall_across_openrouter_upstream_provider_model_names(
    app: Application,
) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("provider-models@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let space_row = spaces::find(owner.id, personal.get()).await?.expect("space");
    let reader = agent(&owner, "Claude laptop", &[(personal, &[notes::READ])]).await?;

    let _http = client::fake().with(
        "openrouter.ai/*",
        client::sequence()
            .push(client::response().status(200).json(json!({
                "model": "BAAI/bge-m3",
                "data": [{ "index": 0, "embedding": [1.0, 0.0, 0.0, 0.0] }]
            })))
            .push(client::response().status(200).json(json!({
                "data": [{ "index": 0, "embedding": [1.0, 0.0, 0.0, 0.0] }]
            })))
            .push(client::response().status(200).json(json!({
                "model": "parasail-bge-m3",
                "data": [{ "index": 0, "embedding": [1.0, 0.0, 0.0, 0.0] }]
            }))),
    );

    let saved = store::create(
        &InSpace::owned(&space_row),
        &Draft {
            title: Title::parse("Receta de arepas").expect("valid"),
            body: Body::parse("Harina precocida, agua tibia y sal.").expect("valid"),
            tags: Tags::default(),
        },
    )
    .await?;

    assert_eq!(
        db::table("note_embeddings")
            .filter(col("user_id").eq(owner.id) & col("note_id").eq(saved.id.get()))
            .count()
            .await?,
        1
    );

    let missing_model = store::create(
        &InSpace::owned(&space_row),
        &Draft {
            title: Title::parse("Missing model response").expect("valid"),
            body: Body::parse("OpenRouter responses without a model name are rejected.").expect("valid"),
            tags: Tags::default(),
        },
    )
    .await?;

    assert_eq!(
        db::table("note_embeddings")
            .filter(col("user_id").eq(owner.id) & col("note_id").eq(missing_model.id.get()))
            .count()
            .await?,
        0
    );

    let found = search(&app, &reader, json!({ "query": "cornmeal flatbread" })).await;
    assert_eq!(found["ranking"], "hybrid", "{found}");
    assert_eq!(ids(&found), vec![saved.id.get()]);

    Ok(())
}

#[laravel::test(app = recall_app)]
async fn recheck_regressions_cover_edited_pages_rate_limited_sweeps_and_vector_expiry(
    app: Application,
) -> laravel::Result<()> {
    turn_on().await?;
    let fake = install(&app);
    let owner = support::user("recheck@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    let space_row = spaces::find(owner.id, personal.get()).await?.expect("space");

    let first_kw = create(&app, &writer, personal, "Alpha", "zebra stripes one", &[]).await;
    let second_kw = create(&app, &writer, personal, "Beta", "zebra stripes two", &[]).await;

    let kw_page1 = search(&app, &writer, json!({ "query": "zebra", "limit": 1 })).await;
    let kw_page1_id = ids(&kw_page1)[0];
    let kw_other_id = if kw_page1_id == first_kw { second_kw } else { first_kw };
    let kw_cursor = kw_page1["next_cursor"].as_str().expect("page 1 cursor").to_owned();

    store::update(
        &InSpace::owned(&space_row),
        NoteId::parse(kw_other_id).expect("id"),
        1,
        &Patch {
            title: None,
            body: Some(Body::parse("annual tax bill").expect("valid")),
            tags: None,
        },
    )
    .await?;

    let kw_page2 = search(
        &app,
        &writer,
        json!({ "query": "zebra", "limit": 1, "cursor": kw_cursor }),
    )
    .await;
    assert!(ids(&kw_page2).is_empty(), "{kw_page2}");

    let vet_a = create(
        &app,
        &writer,
        personal,
        "Vacuna uno",
        "Llevar a la perra al veterinario para la vacuna contra la rabia.",
        &[],
    )
    .await;
    let vet_b = create(
        &app,
        &writer,
        personal,
        "Vacuna dos",
        "Cita con el veterinario de la perra para vacuna de rabia.",
        &[],
    )
    .await;

    let hy_page1 = search(&app, &writer, json!({ "query": VET_QUERY, "limit": 1 })).await;
    assert_eq!(hy_page1["ranking"], "hybrid");
    let hy_page1_id = ids(&hy_page1)[0];
    let hy_other_id = if hy_page1_id == vet_a { vet_b } else { vet_a };
    let hy_cursor = hy_page1["next_cursor"].as_str().expect("hybrid cursor").to_owned();

    store::update(
        &InSpace::owned(&space_row),
        NoteId::parse(hy_other_id).expect("id"),
        1,
        &Patch {
            title: Some(Title::parse("Presupuesto").expect("valid")),
            body: Some(Body::parse("Gastos de viaje en julio.").expect("valid")),
            tags: None,
        },
    )
    .await?;
    let hy_page2 = search(
        &app,
        &writer,
        json!({ "query": VET_QUERY, "limit": 1, "cursor": hy_cursor }),
    )
    .await;
    assert!(ids(&hy_page2).is_empty(), "{hy_page2}");

    let vet_c = create(
        &app,
        &writer,
        personal,
        "Vacuna tres",
        "Segunda cita de veterinario para la perra por vacuna de rabia.",
        &[],
    )
    .await;
    let _ = (vet_a, vet_b, vet_c);
    app.freeze_time();
    let warm = search(&app, &writer, json!({ "query": "rabies shot clinic", "limit": 1 })).await;
    assert_eq!(warm["ranking"], "hybrid");

    app.travel(laravel::time::ToSpan::minutes(14));
    let reused = search(&app, &writer, json!({ "query": "rabies shot clinic", "limit": 1 })).await;
    assert_eq!(reused["ranking"], "hybrid");
    let reused_cursor = reused["next_cursor"].as_str().expect("reused cursor").to_owned();

    app.travel(laravel::time::ToSpan::minutes(2));
    let expired = call(
        &app,
        &writer,
        "search_notes",
        json!({ "query": "rabies shot clinic", "limit": 1, "cursor": reused_cursor }),
    )
    .await;
    assert!(restart_text(&expired).contains("start"), "{expired}");

    let rl_first = create(&app, &writer, personal, "Rate limited first", "Texto primero.", &[]).await;
    let rl_second = create(&app, &writer, personal, "Rate limited second", "Texto segundo.", &[]).await;
    db::table("note_embeddings")
        .filter(col("user_id").eq(owner.id) & col("note_id").is_in(vec![rl_first, rl_second]))
        .delete()
        .await?;
    fake.fail_with(AiError::RateLimited(Some(Duration::from_secs(300))));
    let halted = recall::sweep(10).await?;
    assert_eq!(halted.halted, Some(Halt::CoolingDown));
    assert!(scan_state().await?.last_attempted_note_id >= rl_first);

    app.travel(laravel::time::ToSpan::minutes(6));
    fake.recover();
    let resumed = recall::sweep(10).await?;
    assert!(resumed.indexed >= 1);
    assert!(
        db::table("note_embeddings")
            .filter(col("user_id").eq(owner.id) & col("note_id").eq(rl_second))
            .count()
            .await?
            > 0
    );

    Ok(())
}

#[laravel::test(app = discard_cache_app)]
async fn keyword_pagination_works_when_cache_store_discards(app: Application) -> laravel::Result<()> {
    turn_on().await?;
    let owner = support::user("discard-cache@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;

    let a = create(&app, &writer, personal, "First", "lantern glow one", &[]).await;
    let b = create(&app, &writer, personal, "Second", "lantern glow two", &[]).await;

    let page1 = search(&app, &writer, json!({ "query": "lantern", "limit": 1 })).await;
    assert_eq!(page1["ranking"], "keywords");
    assert_eq!(ids(&page1).len(), 1);
    let cursor = page1["next_cursor"]
        .as_str()
        .expect("cursor on discard cache")
        .to_owned();

    let page2 = search(
        &app,
        &writer,
        json!({ "query": "lantern", "limit": 1, "cursor": cursor }),
    )
    .await;
    assert_eq!(page2["ranking"], "keywords");
    assert_eq!(ids(&page2).len(), 1);
    let combined: BTreeSet<i64> = ids(&page1).into_iter().chain(ids(&page2)).collect();
    assert_eq!(combined, BTreeSet::from([a, b]));

    Ok(())
}

#[laravel::test(app = recall_app)]
async fn repair_command_fails_when_modules_table_is_unreadable(app: Application) -> laravel::Result<()> {
    db::default_connection()?.schema().drop("modules").await?;
    app.command("notes:embed-stale --limit 1").await.assert_failed();
    Ok(())
}

#[laravel::test(app = recall_app)]
async fn a_quiet_search_that_panics_after_its_agent_disconnects_is_still_recorded(
    app: Application,
) -> laravel::Result<()> {
    turn_on().await?;
    let fake = install(&app);
    let owner = support::user("disconnect@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    create(
        &app,
        &writer,
        personal,
        "Veterinario de Luna",
        "Vacuna contra la rabia el jueves.",
        &[],
    )
    .await;

    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let (signal, gate) = (Arc::clone(&started), Arc::clone(&release));
    fake.before_answer(move || {
        let (signal, gate) = (Arc::clone(&signal), Arc::clone(&gate));
        async move {
            signal.notify_one();
            gate.notified().await;
            panic!("the provider call breaks after the agent left");
        }
    });

    tokio::select! {
        response = call(&app, &writer, "search_notes", json!({ "query": VET_QUERY })) => {
            panic!("the search answered before the agent left: {response}")
        }
        () = started.notified() => {}
    }
    release.notify_one();

    let failed = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id) & AuditEntry::tool.eq("search_notes"))
        .use_write_connection();
    let mut recorded = Vec::new();
    for _ in 0..100 {
        recorded = failed.clone().get().await?;
        if !recorded.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].outcome, Some(Outcome::Failed));
    assert_eq!(recorded[0].reason, Some(Reason::Internal));

    Ok(())
}
