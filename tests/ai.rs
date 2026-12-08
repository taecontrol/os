mod support;

use std::fmt::{self, Write as _};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use app::ai::openrouter::{self, BREAKER_KEY};
use app::ai::{AiError, Embeddings};
use app::clients::Client;
use app::config::ai::Ai;
use app::grants::{self, GrantScope};
use app::models::{AuditEntry, GrantMode};
use app::modules::notes::recall::{self, Profile};
use app::modules::notes::{self};
use app::modules::{self, Switch};
use app::spaces::{self, Saved, SpaceName};
use laravel::db::{self, values};
use laravel::http::Method;
use laravel::http::client;
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use support::{call_tool, structured};
use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

const KEY: &str = "sk-or-v1-synthetic-test-key";
const ENDPOINT: &str = "https://openrouter.ai/api/v1/embeddings";
const KEY_CANARY: &str = "sk-or-v1-CANARY-9f3e1b7d2c";
const BODY_CANARY: &str = "ECHOED-BODY-CANARY-51c0a2";

fn openrouter_app() -> Application {
    app::testing::configure()
        .with_env("OPENROUTER_API_KEY", KEY)
        .with_env("AI_EMBEDDINGS_MODEL", "baai/bge-m3")
        .with_env("AI_EMBEDDINGS_DIMENSIONS", "3")
        .create()
}

fn insecure_base_app() -> Application {
    app::testing::configure()
        .with_env("OPENROUTER_API_KEY", KEY)
        .with_env("AI_EMBEDDINGS_MODEL", "baai/bge-m3")
        .with_env("OPENROUTER_BASE_URL", "http://openrouter.ai/api/v1")
        .create()
}

fn canary_app() -> Application {
    app::testing::configure()
        .with_env("MODULES", "notes")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .with_env("OPENROUTER_API_KEY", KEY_CANARY)
        .with_env("AI_EMBEDDINGS_MODEL", "baai/bge-m3")
        .with_env("AI_EMBEDDINGS_DIMENSIONS", "3")
        .create()
}

fn answer(data: Value) -> Value {
    json!({ "object": "list", "model": "baai/bge-m3", "data": data, "usage": { "prompt_tokens": 7, "total_tokens": 7 } })
}

#[laravel::test(app = openrouter_app)]
async fn openrouter_gets_the_model_inputs_dimensions_and_a_no_data_collection_policy(
    _app: Application,
) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "openrouter.ai/*",
            answer(json!([
                { "object": "embedding", "index": 1, "embedding": [0.0, 3.0, 4.0] },
                { "object": "embedding", "index": 0, "embedding": [2.0, 0.0, 0.0] }
            ])),
        )
        .prevent_stray_requests();

    let profile = Embeddings::profile().await.expect("OpenRouter is configured");
    assert_eq!(profile.provider, "openrouter");
    assert_eq!(profile.endpoint, ENDPOINT);
    assert_eq!(profile.model, "baai/bge-m3");
    assert_eq!(profile.dimensions, Some(3));

    let response = Embeddings::of(["first", "second"])
        .generate()
        .await
        .expect("embeddings");
    assert_eq!(response.embeddings, vec![vec![1.0, 0.0, 0.0], vec![0.0, 0.6, 0.8]]);
    assert_eq!(response.model.provider, "openrouter");
    assert_eq!(response.model.model, "baai/bge-m3");
    assert_eq!(response.usage.tokens, 7);

    http.assert_sent_count(1).assert_sent(|request| {
        let data = request.data();
        request.method() == Method::POST
            && request.url() == ENDPOINT
            && request.has_header("authorization", &format!("Bearer {KEY}"))
            && data["model"] == "baai/bge-m3"
            && data["input"] == json!(["first", "second"])
            && data["dimensions"] == 3
            && data["encoding_format"] == "float"
            && data["provider"] == json!({ "data_collection": "deny" })
    });

    let narrowed = Embeddings::of(["third"]).dimensions(2).generate().await;
    assert_eq!(narrowed.err(), Some(AiError::Malformed));
    http.assert_sent(|request| request.data()["dimensions"] == 2);

    Ok(())
}

#[laravel::test(app = openrouter_app)]
async fn answers_with_wrong_shapes_or_unusable_numbers_are_malformed(_app: Application) -> laravel::Result<()> {
    let bodies = [
        answer(json!([{ "index": 0, "embedding": [1.0, 2.0] }])),
        answer(json!([{ "index": 0, "embedding": [0.0, 0.0, 0.0] }])),
        answer(json!([{ "index": 1, "embedding": [1.0, 0.0, 0.0] }])),
        answer(json!([])),
        answer(json!([{ "index": 0, "embedding": [1.0, "x", 0.0] }])),
        json!({ "error": { "message": "upstream" } }),
    ];
    let mut sequence = client::sequence();
    for body in bodies.iter().cloned() {
        sequence = sequence.push(body);
    }
    sequence = sequence
        .push(client::response().body("{\"data\":[{\"index\":0,\"embedding\":[1e400,0,0]}]}"))
        .push(client::response().body("not json"));
    let http = client::fake().with("openrouter.ai/*", sequence);

    for attempt in 0..bodies.len() + 2 {
        let result = Embeddings::of(["only"]).generate().await;
        assert_eq!(result.err(), Some(AiError::Malformed), "answer {attempt}");
    }
    http.assert_sent_count(bodies.len() + 2);

    let duplicate = client::fake().with(
        "openrouter.ai/*",
        answer(json!([
            { "index": 0, "embedding": [1.0, 0.0, 0.0] },
            { "index": 0, "embedding": [0.0, 1.0, 0.0] }
        ])),
    );
    assert_eq!(
        Embeddings::of(["one", "two"]).generate().await.err(),
        Some(AiError::Malformed)
    );
    duplicate.assert_sent_count(1);

    Ok(())
}

#[laravel::test(app = openrouter_app)]
async fn oversized_answers_are_refused_before_parsing(_app: Application) -> laravel::Result<()> {
    let padding = "9".repeat(300 * 1024);
    let body = format!("{{\"data\":[{{\"index\":0,\"embedding\":[1,0,0]}}],\"padding\":\"{padding}\"}}");
    let http = client::fake().with("openrouter.ai/*", client::response().body(body));

    assert_eq!(
        Embeddings::of(["only"]).generate().await.err(),
        Some(AiError::Malformed)
    );
    http.assert_sent_count(1);

    Ok(())
}

#[laravel::test(app = openrouter_app)]
async fn refusals_map_to_closed_errors_and_outages_pause_openrouter(app: Application) -> laravel::Result<()> {
    let http = client::fake().with(
        "openrouter.ai/*",
        client::sequence()
            .push(
                client::response()
                    .status(401)
                    .json(json!({ "error": { "message": "No auth" } })),
            )
            .push(
                client::response()
                    .status(400)
                    .json(json!({ "error": { "message": "Bad" } })),
            )
            .push(
                client::response()
                    .status(302)
                    .header("location", "https://elsewhere.example.com/"),
            )
            .push(
                client::response()
                    .status(503)
                    .json(json!({ "error": { "message": "Down" } })),
            )
            .push(client::response().status(429).header("retry-after", "30"))
            .push(answer(json!([{ "index": 0, "embedding": [1.0, 0.0, 0.0] }]))),
    );
    let embed = async || Embeddings::of(["only"]).generate().await.err();

    assert_eq!(embed().await, Some(AiError::Rejected));
    assert_eq!(embed().await, Some(AiError::Rejected));
    assert_eq!(embed().await, Some(AiError::Rejected));
    http.assert_sent_count(3);

    assert_eq!(embed().await, Some(AiError::Unavailable));
    assert_eq!(embed().await, Some(AiError::Unavailable));
    http.assert_sent_count(4);

    laravel::cache::forget(BREAKER_KEY).await?;
    assert_eq!(embed().await, Some(AiError::RateLimited(Some(Duration::from_secs(30)))));
    http.assert_sent_count(5);
    let until: i64 = laravel::cache::get(BREAKER_KEY).await?.expect("OpenRouter is paused");
    assert_eq!(until - laravel::now().timestamp().as_second(), 30);
    assert_eq!(embed().await, Some(AiError::Unavailable));
    http.assert_sent_count(5);

    app.travel(31.seconds());
    assert_eq!(embed().await, None);
    http.assert_sent_count(6);

    Ok(())
}

#[test]
fn only_https_origins_with_an_empty_or_api_v1_path_are_accepted() {
    assert_eq!(openrouter::endpoint(None).as_deref(), Some(ENDPOINT));
    assert_eq!(openrouter::endpoint(Some("  ")).as_deref(), Some(ENDPOINT));
    assert_eq!(
        openrouter::endpoint(Some("https://openrouter.ai/api/v1/")).as_deref(),
        Some(ENDPOINT)
    );
    assert_eq!(
        openrouter::endpoint(Some("https://gateway.example.com")).as_deref(),
        Some("https://gateway.example.com/embeddings")
    );
    assert_eq!(
        openrouter::endpoint(Some("https://gateway.example.com:8443/api/v1")).as_deref(),
        Some("https://gateway.example.com:8443/api/v1/embeddings")
    );
    for refused in [
        "http://openrouter.ai/api/v1",
        "https://user:secret@openrouter.ai/api/v1",
        "https://user@openrouter.ai",
        "https://openrouter.ai/api/v1?key=x",
        "https://openrouter.ai/api/v1#top",
        "https://openrouter.ai/api/v2",
        "https://openrouter.ai/other",
        "file:///etc/passwd",
        "not a url",
    ] {
        assert_eq!(openrouter::endpoint(Some(refused)), None, "{refused}");
    }
}

fn key_only_app() -> Application {
    app::testing::configure().with_env("OPENROUTER_API_KEY", KEY).create()
}

fn blank_model_app() -> Application {
    app::testing::configure()
        .with_env("OPENROUTER_API_KEY", KEY)
        .with_env("AI_EMBEDDINGS_MODEL", "   ")
        .create()
}

fn chosen_model_app() -> Application {
    app::testing::configure()
        .with_env("OPENROUTER_API_KEY", KEY)
        .with_env("AI_EMBEDDINGS_MODEL", "openai/text-embedding-3-small")
        .create()
}

async fn assert_embeds_with(model: &str) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "openrouter.ai/*",
            json!({ "model": model, "data": [{ "index": 0, "embedding": [1.0, 0.0, 0.0] }] }),
        )
        .prevent_stray_requests();

    let profile = Embeddings::profile().await.expect("OpenRouter is configured");
    assert_eq!(profile.model, model);

    let response = Embeddings::of(["probe"]).generate().await?;
    assert_eq!(response.model.model, model);
    http.assert_sent_count(1)
        .assert_sent(|request| request.data()["model"] == model);

    Ok(())
}

#[laravel::test(app = key_only_app)]
async fn the_key_alone_embeds_with_bge_m3(_app: Application) -> laravel::Result<()> {
    assert_embeds_with("baai/bge-m3").await
}

#[laravel::test(app = blank_model_app)]
async fn a_blank_model_falls_back_to_bge_m3(_app: Application) -> laravel::Result<()> {
    assert_embeds_with("baai/bge-m3").await
}

#[laravel::test(app = chosen_model_app)]
async fn a_configured_model_replaces_bge_m3(_app: Application) -> laravel::Result<()> {
    assert_embeds_with("openai/text-embedding-3-small").await
}

#[laravel::test(app = insecure_base_app)]
async fn an_insecure_base_url_leaves_openrouter_unconfigured(_app: Application) -> laravel::Result<()> {
    let http = client::fake();

    assert_eq!(Embeddings::profile().await, None);
    assert_eq!(
        Embeddings::of(["only"]).generate().await.err(),
        Some(AiError::NotConfigured)
    );
    http.assert_nothing_sent();

    Ok(())
}

static CAPTURED: Mutex<String> = Mutex::new(String::new());
static INSTALLED: OnceLock<bool> = OnceLock::new();

struct Capture {
    next: AtomicU64,
}

struct Fields<'a>(&'a mut String);

impl Visit for Fields<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        let _ = write!(self.0, " {}={value:?}", field.name());
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        let _ = write!(self.0, " {}={value}", field.name());
    }
}

impl Capture {
    fn push(&self, line: String) {
        let mut captured = CAPTURED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        captured.push_str(&line);
        captured.push('\n');
    }
}

impl Subscriber for Capture {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(LevelFilter::TRACE)
    }

    fn new_span(&self, attributes: &Attributes<'_>) -> Id {
        let mut line = format!(
            "span {} {}",
            attributes.metadata().target(),
            attributes.metadata().name()
        );
        attributes.record(&mut Fields(&mut line));
        self.push(line);
        Id::from_u64(self.next.fetch_add(1, Ordering::Relaxed) + 1)
    }

    fn record(&self, _span: &Id, values: &Record<'_>) {
        let mut line = "record".to_owned();
        values.record(&mut Fields(&mut line));
        self.push(line);
    }

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = format!("event {} {}", event.metadata().level(), event.metadata().target());
        event.record(&mut Fields(&mut line));
        self.push(line);
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

fn capture_traces() {
    INSTALLED.get_or_init(|| {
        tracing::subscriber::set_global_default(Capture {
            next: AtomicU64::new(0),
        })
        .is_ok()
    });
}

fn captured() -> String {
    CAPTURED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

fn echo(status: u16) -> client::FakeResponse {
    client::response()
        .status(status)
        .header("retry-after", "1")
        .body(format!(
            "{{\"error\":{{\"message\":\"{BODY_CANARY} bad key {KEY_CANARY}\",\"metadata\":{{\"raw\":\"{BODY_CANARY}\"}}}}}}"
        ))
}

fn assert_clean(haystack: &str, place: &str) {
    assert!(!haystack.contains(KEY_CANARY), "the key leaked into {place}");
    assert!(!haystack.contains(BODY_CANARY), "a provider body leaked into {place}");
}

#[laravel::test(app = canary_app)]
async fn the_openrouter_key_and_provider_bodies_never_reach_logs_errors_audits_or_replies(
    app: Application,
) -> laravel::Result<()> {
    capture_traces();
    let http = client::fake().with(
        "openrouter.ai/*",
        client::sequence()
            .push(echo(401))
            .push(echo(500))
            .push(echo(429))
            .when_empty(echo(502)),
    );
    modules::turn(notes::KEY, Switch::On).await?;
    let owner = support::user("canary@example.com").await?;
    let Saved::Saved(personal) = spaces::create(owner.id, &SpaceName::parse("Personal").expect("valid")).await? else {
        panic!("a new Space");
    };
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    for key in [notes::READ, notes::WRITE] {
        grants::set(
            owner.id,
            issued.connection_id,
            key,
            GrantScope::Space(app::spaces::SpaceId::new(personal.id)),
            GrantMode::Allow,
        )
        .await?;
    }

    let mut replies = String::new();
    let (_, created) = call_tool(
        &app,
        &issued.token,
        "create_note",
        json!({ "space": personal.id, "title": "Veterinario", "body": "Vacuna de la perra." }),
    )
    .await;
    assert_eq!(created["result"]["isError"], false, "{created}");
    replies.push_str(&created.to_string());
    let note_id = structured(&created)["note"]["id"].as_i64().expect("a note id");

    let profile = Profile::current().await.expect("OpenRouter is configured");
    db::table("note_embedding_profiles")
        .insert_or_ignore(values! {
            id: profile.id.as_str(),
            provider: "openrouter",
            model: "baai/bge-m3",
            dimensions: 3_i64,
            recipe_version: recall::RECIPE_VERSION,
            last_attempted_note_id: 0_i64,
            high_water_note_id: 0_i64,
            created_at: laravel::now().timestamp(),
        })
        .await?;
    db::table("note_embeddings")
        .insert(values! {
            user_id: owner.id,
            note_id: note_id,
            profile_id: profile.id.as_str(),
            chunks: 1_i64,
            embedding: recall::pack(&[vec![1.0, 0.0, 0.0]]),
            updated_at: laravel::now().timestamp(),
        })
        .await?;

    let (_, searched) = call_tool(&app, &issued.token, "search_notes", json!({ "query": "dog shot" })).await;
    assert_eq!(structured(&searched)["ranking"], "keywords", "{searched}");
    replies.push_str(&searched.to_string());

    laravel::cache::forget(BREAKER_KEY).await?;
    let direct = Embeddings::of(["probe"]).generate().await.expect_err("a refusal");
    assert!(matches!(direct, AiError::RateLimited(_)));
    laravel::cache::forget(BREAKER_KEY).await?;
    let command = app.command("notes:embed-stale --limit 5").await;
    command.assert_successful();
    replies.push_str(command.output());
    replies.push_str(command.error_output());

    http.assert_sent(|request| request.has_header("authorization", &format!("Bearer {KEY_CANARY}")));
    assert!(http.sent().len() >= 3);

    for error in [
        AiError::NotConfigured,
        AiError::Unavailable,
        AiError::RateLimited(Some(Duration::from_secs(1))),
        AiError::Rejected,
        AiError::Malformed,
        direct,
    ] {
        assert_clean(&format!("{error} {error:?}"), "an AI error");
    }
    let config = laravel::config();
    let section = config.section::<Ai>();
    assert_eq!(format!("{:?}", section.openrouter_key), "Some([redacted])");
    assert_clean(&format!("{:?}", section.openrouter_key), "the config section");

    let audits = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .get()
        .await?;
    assert!(!audits.is_empty());
    assert_clean(&serde_json::to_string(&audits)?, "audit entries");
    assert_clean(&replies, "MCP replies and console output");

    let traces = captured();
    assert!(
        traces.contains("OpenRouter didn't return embeddings"),
        "tracing was captured"
    );
    assert!(traces.contains("http_client"), "client spans were captured");
    assert_clean(&traces, "tracing output");

    Ok(())
}

fn zero_dimensions_app() -> Application {
    app::testing::configure()
        .with_env("MODULES", "notes")
        .with_env("OPENROUTER_API_KEY", "or-zero-dim-key")
        .with_env("AI_EMBEDDINGS_MODEL", "baai/bge-m3")
        .with_env("AI_EMBEDDINGS_DIMENSIONS", "0")
        .create()
}

#[laravel::test(app = zero_dimensions_app)]
async fn zero_dimensions_leaves_openrouter_unconfigured(_app: Application) -> laravel::Result<()> {
    assert_eq!(Embeddings::profile().await, None);
    assert_eq!(
        Embeddings::of(["probe"]).generate().await.unwrap_err(),
        AiError::NotConfigured
    );
    Ok(())
}

#[laravel::test(app = openrouter_app)]
async fn provider_model_ids_retry_after_variants_and_extreme_norms_are_handled(
    app: Application,
) -> laravel::Result<()> {
    app.freeze_time();
    let now = laravel::now().timestamp().as_second();

    let builder = Embeddings::of(["private note text"]);
    assert!(!format!("{builder:?}").contains("private note text"));

    let http = client::fake().with(
        "openrouter.ai/*",
        client::sequence()
            .push(client::response().status(200).json(json!({
                "model": "BAAI/bge-m3",
                "data": [{ "index": 0, "embedding": [3.0, 4.0, 0.0] }]
            })))
            .push(client::response().status(200).json(json!({
                "model": "parasail-bge-m3",
                "data": [{ "index": 0, "embedding": [0.0, 3.0, 4.0] }]
            })))
            .push(client::response().status(200).json(json!({
                "model": "cohere/embed-v4.0",
                "data": [{ "index": 0, "embedding": [1.0, 0.0, 0.0] }]
            })))
            .push(client::response().status(200).json(json!({
                "data": [{ "index": 0, "embedding": [1.0, 0.0, 0.0] }]
            })))
            .push(client::response().status(200).json(json!({
                "model": "   ",
                "data": [{ "index": 0, "embedding": [0.0, 1.0, 0.0] }]
            })))
            .push(client::response().status(200).json(json!({
                "model": "baai/bge-m3",
                "data": [
                    { "index": 0, "embedding": [1e-20, 0.0, 0.0] },
                    { "index": 1, "embedding": [1e200, 0.0, 0.0] }
                ]
            })))
            .push(client::response().status(503).header("retry-after", "300"))
            .push(client::response().status(429).header("retry-after", "7200")),
    );

    let deepinfra = Embeddings::of(["a"]).generate().await?;
    assert_eq!(deepinfra.model.model, "BAAI/bge-m3");
    assert_eq!(deepinfra.embeddings, vec![vec![0.6, 0.8, 0.0]]);

    let parasail = Embeddings::of(["a"]).generate().await?;
    assert_eq!(parasail.model.model, "parasail-bge-m3");
    assert_eq!(parasail.embeddings, vec![vec![0.0, 0.6, 0.8]]);

    let canonical = Embeddings::of(["a"]).generate().await?;
    assert_eq!(canonical.model.model, "cohere/embed-v4.0");
    assert_eq!(canonical.embeddings, vec![vec![1.0, 0.0, 0.0]]);

    assert_eq!(Embeddings::of(["a"]).generate().await.unwrap_err(), AiError::Malformed);
    assert_eq!(Embeddings::of(["a"]).generate().await.unwrap_err(), AiError::Malformed);

    let extreme = Embeddings::of(["tiny", "huge"]).generate().await?;
    assert!((extreme.embeddings[0][0] - 1.0).abs() < 1e-6);
    assert!((extreme.embeddings[1][0] - 1.0).abs() < 1e-6);

    assert_eq!(
        Embeddings::of(["a"]).generate().await.unwrap_err(),
        AiError::RateLimited(Some(Duration::from_secs(300)))
    );
    assert_eq!(laravel::cache::get::<i64>(BREAKER_KEY).await?, Some(now + 300));

    laravel::cache::forget(BREAKER_KEY).await?;
    assert_eq!(
        Embeddings::of(["a"]).generate().await.unwrap_err(),
        AiError::RateLimited(Some(Duration::from_secs(3_600)))
    );
    assert_eq!(laravel::cache::get::<i64>(BREAKER_KEY).await?, Some(now + 3_600));

    let (imf_date, rfc850_date, asctime_date) = {
        let target = laravel::now().timestamp() + laravel::time::ToSpan::seconds(300);
        let zoned = target.to_zoned_datetime(laravel::time::tz::TimeZone::UTC);
        let month = match zoned.month() {
            1 => "Jan",
            2 => "Feb",
            3 => "Mar",
            4 => "Apr",
            5 => "May",
            6 => "Jun",
            7 => "Jul",
            8 => "Aug",
            9 => "Sep",
            10 => "Oct",
            11 => "Nov",
            _ => "Dec",
        };
        let imf = format!(
            "Sun, {:02} {month} {:04} {:02}:{:02}:{:02} GMT",
            zoned.day(),
            zoned.year(),
            zoned.hour(),
            zoned.minute(),
            zoned.second()
        );
        let rfc850 = format!(
            "Sunday, {:02}-{month}-{:02} {:02}:{:02}:{:02} GMT",
            zoned.day(),
            zoned.year() % 100,
            zoned.hour(),
            zoned.minute(),
            zoned.second()
        );
        let asctime = format!(
            "Sun {month} {:>2} {:02}:{:02}:{:02} {:04}",
            zoned.day(),
            zoned.hour(),
            zoned.minute(),
            zoned.second(),
            zoned.year()
        );
        (imf, rfc850, asctime)
    };
    let _http2 = client::fake().with(
        "openrouter.ai/*",
        client::sequence()
            .push(client::response().status(429).header("retry-after", &imf_date))
            .push(client::response().status(429).header("retry-after", &rfc850_date))
            .push(client::response().status(429).header("retry-after", &asctime_date)),
    );
    for _ in 0..3 {
        laravel::cache::forget(BREAKER_KEY).await?;
        assert_eq!(
            Embeddings::of(["a"]).generate().await.unwrap_err(),
            AiError::RateLimited(Some(Duration::from_secs(300)))
        );
        assert_eq!(laravel::cache::get::<i64>(BREAKER_KEY).await?, Some(now + 300));
    }
    assert_eq!(http.sent().len(), 8);

    let nan_bytes = f32::NAN.to_le_bytes();
    assert_eq!(recall::unpack(&nan_bytes), None);

    Ok(())
}
