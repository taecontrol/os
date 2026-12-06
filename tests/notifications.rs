mod support;

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use app::clients::Client;
use app::grants::{self, GrantScope};
use app::models::{AuditEntry, GrantMode, Notification, Outcome, PushSubscription, Reason};
use app::notifications;
use app::push::transport::{Answer, Outgoing, PushTransport, Unreached};
use app::push::{self, Subscription};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::db;
use laravel::testing::prelude::*;
use ring::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral};
use ring::rand::SystemRandom;
use serde_json::Value;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

struct RecordedPush {
    endpoint: String,
    authorization: String,
    body: Vec<u8>,
}

struct FakeTransport {
    responder: Arc<dyn Fn(&Outgoing) -> Answer + Send + Sync>,
    recorded: Arc<Mutex<Vec<RecordedPush>>>,
}

impl FakeTransport {
    fn new(
        responder: impl Fn(&Outgoing) -> Answer + Send + Sync + 'static,
    ) -> (Arc<Self>, Arc<Mutex<Vec<RecordedPush>>>) {
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let transport = Arc::new(Self {
            responder: Arc::new(responder),
            recorded: recorded.clone(),
        });
        (transport, recorded)
    }
}

impl PushTransport for FakeTransport {
    fn send(&self, outgoing: Outgoing) -> Pin<Box<dyn Future<Output = Answer> + Send + '_>> {
        let answer = (self.responder)(&outgoing);
        self.recorded.lock().unwrap().push(RecordedPush {
            endpoint: outgoing.endpoint.as_str().to_owned(),
            authorization: outgoing.authorization,
            body: outgoing.body,
        });
        Box::pin(async move { answer })
    }
}

fn test_push_key() -> &'static str {
    static KEY: OnceLock<String> = OnceLock::new();
    KEY.get_or_init(|| push::new_private_key().expect("key"))
}

fn with_push_key() -> Application {
    app::testing::configure()
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .with_env(push::KEY_SETTING, test_push_key())
        .create()
}

async fn mcp_call(app: &Application, token: &str, body: Value) -> (StatusCode, Value) {
    let response = app
        .post("/mcp")
        .token(token)
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(body.to_string())
        .await;
    let status = response.status();
    let json = if status == StatusCode::OK {
        response.json()
    } else {
        Value::Null
    };
    (status, json)
}

async fn list_tools(app: &Application, token: &str) -> Value {
    let (status, json) = mcp_call(app, token, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).await;
    assert_eq!(status, StatusCode::OK);
    json
}

async fn call_send(app: &Application, token: &str, arguments: Value) -> (StatusCode, Value) {
    mcp_call(
        app,
        token,
        json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "send_notification",
                "arguments": arguments
            }
        }),
    )
    .await
}

#[laravel::test(app = with_push_key)]
async fn mcp_tools_list_reflects_grants_and_fails_closed_when_grants_unavailable(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("tools-list@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;

    let empty = list_tools(&app, &issued.token).await;
    assert_eq!(empty["result"]["tools"], json!([]));
    assert_eq!(
        AuditEntry::query()
            .filter(AuditEntry::user_id.eq(owner.id))
            .count()
            .await?,
        0
    );

    grants::set(
        owner.id,
        issued.connection_id,
        notifications::SEND,
        GrantScope::Installation,
        GrantMode::Allow,
    )
    .await?;
    let allowed = list_tools(&app, &issued.token).await;
    assert_eq!(allowed["result"]["tools"][0]["name"], "send_notification");

    db::query!("UPDATE grants SET mode = 'ask'").update().await?;
    let ask = list_tools(&app, &issued.token).await;
    assert_eq!(ask["result"]["tools"][0]["name"], "send_notification");

    db::query!("UPDATE grants SET mode = 'deny'").update().await?;
    let denied = list_tools(&app, &issued.token).await;
    assert_eq!(denied["result"]["tools"], json!([]));

    grants::remove(
        owner.id,
        issued.connection_id,
        notifications::SEND,
        GrantScope::Installation,
    )
    .await?;
    let removed = list_tools(&app, &issued.token).await;
    assert_eq!(removed["result"]["tools"], json!([]));

    db::query!("DROP TABLE grants").statement().await?;
    let failed = list_tools(&app, &issued.token).await;
    assert_eq!(failed["error"]["code"], -32603);

    Ok(())
}

#[laravel::test(app = with_push_key)]
async fn allowed_agent_sends_encrypted_declarative_push_and_removes_dead_phone_safely(
    app: Application,
) -> laravel::Result<()> {
    let private_key = test_push_key();
    let owner = support::user("push-send@example.com").await?;
    let other = support::user("push-other@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    grants::set(
        owner.id,
        issued.connection_id,
        notifications::SEND,
        GrantScope::Installation,
        GrantMode::Allow,
    )
    .await?;

    let rng = SystemRandom::new();
    let ua_private = EphemeralPrivateKey::generate(&ECDH_P256, &rng).expect("ua key");
    let ua_public = ua_private.compute_public_key().expect("ua pub");
    let ua_public_b64 = URL_SAFE_NO_PAD.encode(ua_public.as_ref());
    let auth_bytes = [11u8; 16];
    let auth_b64 = URL_SAFE_NO_PAD.encode(auth_bytes);

    let live_endpoint = support::apple_address("live-secret-path-111");
    let dead_endpoint = support::apple_address("dead-secret-path-222");
    let other_endpoint = support::apple_address("other-user-phone-333");

    assert!(
        push::subscribe(
            &owner,
            Subscription {
                endpoint: &live_endpoint,
                p256dh: &ua_public_b64,
                auth: &auth_b64,
            }
        )
        .await?
    );
    assert!(
        push::subscribe(
            &owner,
            Subscription {
                endpoint: &dead_endpoint,
                p256dh: support::PHONE_KEY,
                auth: support::PHONE_SECRET,
            }
        )
        .await?
    );
    assert!(
        push::subscribe(
            &other,
            Subscription {
                endpoint: &other_endpoint,
                p256dh: support::OTHER_PHONE_KEY,
                auth: support::OTHER_PHONE_SECRET,
            }
        )
        .await?
    );

    let dead_clone = dead_endpoint.clone();
    let (transport, recorded) = FakeTransport::new(move |outgoing| {
        if outgoing.endpoint.as_str() == dead_clone {
            Answer::Gone
        } else {
            Answer::Accepted
        }
    });
    app.swap_as::<dyn PushTransport>(transport);

    let (status, response) = call_send(
        &app,
        &issued.token,
        json!({
            "message": "Deploy finished",
            "details": "## Summary\n- All checks green",
            "purpose": "Share deploy result",
            "session": "deploy-42"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response["result"]["isError"], false);
    assert_eq!(response["result"]["structuredContent"]["outcome"], "sent");

    let serialized_response = response.to_string();
    assert!(!serialized_response.contains("live-secret-path-111"));
    assert!(!serialized_response.contains("dead-secret-path-222"));
    assert!(!serialized_response.contains(&ua_public_b64));
    assert!(!serialized_response.contains(&auth_b64));
    assert!(!serialized_response.contains(private_key));
    assert!(!serialized_response.contains(&issued.token));

    assert!(push::holds(owner.id, &live_endpoint).await?);
    assert!(!push::holds(owner.id, &dead_endpoint).await?);
    assert!(push::holds(other.id, &other_endpoint).await?);

    let entry = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .first()
        .await?
        .expect("audit entry");
    assert_eq!(entry.outcome, Some(Outcome::Succeeded));
    assert_eq!(entry.reason, None);
    assert_eq!(entry.claimed_purpose.as_deref(), Some("Share deploy result"));
    assert_eq!(entry.claimed_session.as_deref(), Some("deploy-42"));

    let sent_pushes = recorded.lock().unwrap();
    assert_eq!(sent_pushes.len(), 2);
    let live_push = sent_pushes
        .iter()
        .find(|push| push.endpoint == live_endpoint)
        .expect("live push");
    assert!(live_push.authorization.starts_with("vapid t="));

    let salt: [u8; 16] = live_push.body[..16].try_into().unwrap();
    let as_public = &live_push.body[21..86];
    let mut ciphertext = live_push.body[86..].to_vec();
    let shared = agree_ephemeral(ua_private, &UnparsedPublicKey::new(&ECDH_P256, as_public), |secret| {
        secret.to_vec()
    })
    .expect("ecdh");
    let keys = push::crypto::derive_keys(&shared, &auth_bytes, ua_public.as_ref(), as_public, &salt).expect("derive");
    let opener = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &keys.cek).expect("cek"));
    let opened = opener
        .open_in_place(Nonce::assume_unique_for_key(keys.nonce), Aad::empty(), &mut ciphertext)
        .expect("decrypt");
    let decrypted: Value = serde_json::from_slice(&opened[..opened.len() - 1]).expect("declarative json");
    assert_eq!(decrypted["web_push"], 8030);
    assert_eq!(decrypted["notification"]["title"], "Synthetic agent");
    assert_eq!(decrypted["notification"]["body"], "Deploy finished");
    assert!(
        decrypted["notification"]["navigate"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/inbox/{}", entry.id))
    );

    Ok(())
}

#[laravel::test(app = with_push_key)]
async fn resubscribing_increments_revision_and_spares_subscription_from_stale_410(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("revision-guard@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    grants::set(
        owner.id,
        issued.connection_id,
        notifications::SEND,
        GrantScope::Installation,
        GrantMode::Allow,
    )
    .await?;

    let endpoint = support::apple_address("re-confirmed-phone");
    assert!(
        push::subscribe(
            &owner,
            Subscription {
                endpoint: &endpoint,
                p256dh: support::PHONE_KEY,
                auth: support::PHONE_SECRET,
            }
        )
        .await?
    );
    let initial = PushSubscription::query()
        .filter(PushSubscription::user_id.eq(owner.id))
        .first()
        .await?
        .expect("subscription");
    assert_eq!(initial.revision, 1);

    let owner_clone = owner.clone();
    let endpoint_clone = endpoint.clone();
    let (transport, _) = FakeTransport::new(move |_| Answer::Gone);
    struct RenewingTransport {
        owner: app::models::User,
        endpoint: String,
    }
    impl PushTransport for RenewingTransport {
        fn send(&self, _outgoing: Outgoing) -> Pin<Box<dyn Future<Output = Answer> + Send + '_>> {
            let owner = self.owner.clone();
            let endpoint = self.endpoint.clone();
            Box::pin(async move {
                let _ = push::subscribe(
                    &owner,
                    Subscription {
                        endpoint: &endpoint,
                        p256dh: support::OTHER_PHONE_KEY,
                        auth: support::OTHER_PHONE_SECRET,
                    },
                )
                .await;
                Answer::Gone
            })
        }
    }
    let _ = transport;
    app.swap_as::<dyn PushTransport>(Arc::new(RenewingTransport {
        owner: owner_clone,
        endpoint: endpoint_clone,
    }));

    let (_, response) = call_send(&app, &issued.token, json!({ "message": "Check revision" })).await;
    assert_eq!(response["result"]["structuredContent"]["reason"], "no_recipients");

    let surviving = PushSubscription::query()
        .filter(PushSubscription::user_id.eq(owner.id))
        .first()
        .await?
        .expect("renewed subscription survived stale 410");
    assert_eq!(surviving.revision, 2);

    Ok(())
}

#[laravel::test(app = with_push_key)]
async fn refusals_failures_invalid_input_and_fail_closed_gate_behave_as_agreed(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("gate-matrix@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;

    let (transport, recorded) = FakeTransport::new(|_| Answer::Accepted);
    app.swap_as::<dyn PushTransport>(transport);

    let (_, refused) = call_send(
        &app,
        &issued.token,
        json!({
            "message": "Should be refused",
            "details": "Stored so user can inspect it",
            "purpose": "User approved this"
        }),
    )
    .await;
    assert_eq!(refused["result"]["isError"], true);
    assert_eq!(refused["result"]["structuredContent"]["outcome"], "refused");
    assert_eq!(refused["result"]["structuredContent"]["reason"], "not_granted");
    assert_eq!(recorded.lock().unwrap().len(), 0);

    let refused_entry = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .order_by(AuditEntry::id.desc())
        .first()
        .await?
        .expect("refused entry");
    assert_eq!(refused_entry.outcome, Some(Outcome::Refused));
    assert_eq!(refused_entry.reason, Some(Reason::NotGranted));
    let saved_refused_content = Notification::query()
        .filter(Notification::audit_entry_id.eq(refused_entry.id))
        .first()
        .await?
        .expect("valid content saved on refusal");
    assert_eq!(saved_refused_content.message, "Should be refused");

    grants::set(
        owner.id,
        issued.connection_id,
        notifications::SEND,
        GrantScope::Installation,
        GrantMode::Allow,
    )
    .await?;
    db::query!("UPDATE grants SET mode = 'ask'").update().await?;
    let (_, ask_refused) = call_send(&app, &issued.token, json!({ "message": "Needs ask" })).await;
    assert_eq!(
        ask_refused["result"]["structuredContent"]["reason"],
        "approval_unavailable"
    );
    assert_eq!(recorded.lock().unwrap().len(), 0);

    db::query!("UPDATE grants SET mode = 'allow'").update().await?;
    let (_, invalid) = call_send(&app, &issued.token, json!({ "message": "   " })).await;
    assert_eq!(invalid["result"]["isError"], true);
    assert_eq!(invalid["result"]["structuredContent"]["outcome"], "invalid");
    assert_eq!(invalid["result"]["structuredContent"]["reason"], "invalid_input");
    let invalid_entry = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .order_by(AuditEntry::id.desc())
        .first()
        .await?
        .expect("invalid entry");
    assert_eq!(invalid_entry.outcome, Some(Outcome::Failed));
    assert_eq!(invalid_entry.reason, Some(Reason::InvalidInput));
    assert!(invalid_entry.finished_at.is_some());
    assert!(
        Notification::query()
            .filter(Notification::audit_entry_id.eq(invalid_entry.id))
            .first()
            .await?
            .is_none()
    );

    let (_, no_device) = call_send(&app, &issued.token, json!({ "message": "No phone yet" })).await;
    assert_eq!(no_device["result"]["structuredContent"]["reason"], "no_recipients");

    assert!(
        push::subscribe(
            &owner,
            Subscription {
                endpoint: &support::apple_address("timeout-phone"),
                p256dh: support::PHONE_KEY,
                auth: support::PHONE_SECRET,
            }
        )
        .await?
    );
    let (timeout_transport, _) = FakeTransport::new(|_| Answer::Unreachable(Unreached::Timeout));
    app.swap_as::<dyn PushTransport>(timeout_transport);
    let (_, timed_out) = call_send(&app, &issued.token, json!({ "message": "Timed out" })).await;
    assert_eq!(timed_out["result"]["structuredContent"]["reason"], "timed_out");

    let (error_transport, _) = FakeTransport::new(|_| Answer::ServerError(503));
    app.swap_as::<dyn PushTransport>(error_transport);
    let (_, unreachable) = call_send(&app, &issued.token, json!({ "message": "Apple 503" })).await;
    assert_eq!(unreachable["result"]["structuredContent"]["reason"], "unreachable");

    let (_, unknown_tool) = mcp_call(
        &app,
        &issued.token,
        json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "tools/call",
            "params": { "name": "unknown_tool", "arguments": {} }
        }),
    )
    .await;
    assert_eq!(unknown_tool["error"]["code"], -32602);

    let (fail_closed_transport, fail_closed_recorded) = FakeTransport::new(|_| Answer::Accepted);
    app.swap_as::<dyn PushTransport>(fail_closed_transport);
    db::query!("DROP TABLE notifications").statement().await?;
    db::query!("DROP TABLE audit_entries").statement().await?;
    let (_, unavailable) = call_send(&app, &issued.token, json!({ "message": "Must not run" })).await;
    assert_eq!(unavailable["error"]["code"], -32603);
    assert_eq!(fail_closed_recorded.lock().unwrap().len(), 0);

    Ok(())
}

#[laravel::test(app = with_push_key)]
async fn inactive_connection_auth_refusals_are_audited_while_unknown_tokens_are_not(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("auth-refusals@example.com").await?;
    let revoked = support::connection(&owner, Client::ClaudeAi, 30).await?;
    let expired = support::connection(&owner, Client::Codex, 7).await?;
    let blocked = support::connection(&owner, Client::ClaudeCode, 30).await?;

    app::agents::revoke(owner.id, revoked.connection_id).await?;
    let (status, _) = call_send(&app, &revoked.token, json!({ "message": "ignored" })).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = call_send(&app, &blocked.token, json!({ "message": "ignored" })).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = call_send(&app, "os_at_unknown_random_token", json!({ "message": "ignored" })).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    app.travel(8.days());
    let (status, _) = call_send(&app, &expired.token, json!({ "message": "ignored" })).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let entries = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .order_by(AuditEntry::id.asc())
        .get()
        .await?;
    assert_eq!(entries.len(), 3);
    assert!(entries.iter().all(|entry| entry.capability.is_none()));
    assert!(entries.iter().all(|entry| entry.outcome == Some(Outcome::Refused)));
    assert_eq!(entries[0].reason, Some(Reason::ConnectionRevoked));
    assert_eq!(entries[1].reason, Some(Reason::ClientBlocked));
    assert_eq!(entries[2].reason, Some(Reason::ConnectionExpired));

    Ok(())
}

struct TraceCapture {
    lines: Arc<Mutex<Vec<String>>>,
    next_id: AtomicU64,
}

struct FieldCollector(String);

impl Visit for FieldCollector {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        use fmt::Write;
        let _ = write!(&mut self.0, " {}={value:?}", field.name());
    }
}

impl Subscriber for TraceCapture {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, span: &Attributes<'_>) -> Id {
        let mut collected = FieldCollector(span.metadata().name().to_owned());
        span.record(&mut collected);
        self.lines.lock().unwrap().push(collected.0);
        Id::from_u64(self.next_id.fetch_add(1, Ordering::Relaxed))
    }

    fn record(&self, _span: &Id, values: &Record<'_>) {
        let mut collected = FieldCollector(String::new());
        values.record(&mut collected);
        self.lines.lock().unwrap().push(collected.0);
    }

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut collected = FieldCollector(event.metadata().target().to_owned());
        event.record(&mut collected);
        self.lines.lock().unwrap().push(collected.0);
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

#[laravel::test(app = with_push_key)]
async fn secrets_never_appear_in_trace_logs_tool_responses_audit_rows_or_inbox_props(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("secret-scan@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    grants::set(
        owner.id,
        issued.connection_id,
        notifications::SEND,
        GrantScope::Installation,
        GrantMode::Allow,
    )
    .await?;

    let secret_segment = "ultra-secret-endpoint-capability-999888";
    let endpoint = support::apple_address(secret_segment);
    assert!(
        push::subscribe(
            &owner,
            Subscription {
                endpoint: &endpoint,
                p256dh: support::PHONE_KEY,
                auth: support::PHONE_SECRET,
            }
        )
        .await?
    );

    let (transport, _) = FakeTransport::new(|_| Answer::ServerError(503));
    app.swap_as::<dyn PushTransport>(transport);

    let lines = Arc::new(Mutex::new(Vec::new()));
    let subscriber = TraceCapture {
        lines: lines.clone(),
        next_id: AtomicU64::new(1),
    };
    let _guard = tracing::subscriber::set_default(subscriber);

    let (_, tool_response) = call_send(&app, &issued.token, json!({ "message": "Check secret isolation" })).await;

    let signed_in = support::sign_in(&app, &owner.email, support::PASSWORD).await;
    let inbox_html = app.get("/inbox").with_cookies_from(&signed_in).await.text();
    let entry = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .first()
        .await?
        .expect("entry");
    let detail_html = app
        .get(format!("/inbox/{}", entry.id))
        .with_cookies_from(&signed_in)
        .await
        .text();
    let notification = Notification::query()
        .filter(Notification::audit_entry_id.eq(entry.id))
        .first()
        .await?
        .expect("notification");

    let captured_logs = lines.lock().unwrap().join("\n");
    let combined = format!(
        "{captured_logs}\n{}\n{inbox_html}\n{detail_html}\n{entry:?}\n{notification:?}",
        tool_response
    );

    for secret in [
        secret_segment,
        support::PHONE_KEY,
        support::PHONE_SECRET,
        test_push_key(),
        issued.token.as_str(),
    ] {
        assert!(!combined.contains(secret), "secret leaked: {secret}");
    }

    Ok(())
}

#[laravel::test(app = with_push_key)]
async fn mcp_rejects_requests_outside_advertised_input_schema(app: Application) -> laravel::Result<()> {
    let owner = support::user("schema-strict@example.com").await?;
    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    grants::set(
        owner.id,
        issued.connection_id,
        notifications::SEND,
        GrantScope::Installation,
        GrantMode::Allow,
    )
    .await?;

    let invalid_payloads = [
        json!({ "message": format!("{} ", "a".repeat(200)) }),
        json!({ "message": "ok", "details": Value::Null }),
        json!({ "message": "ok", "details": " ".repeat(10_001) }),
        json!({ "message": "ok", "purpose": Value::Null }),
        json!({ "message": "ok", "session": "s".repeat(129) }),
    ];

    for payload in invalid_payloads {
        let (status, response) = call_send(&app, &issued.token, payload).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(response["result"]["isError"], true);
        assert_eq!(response["result"]["structuredContent"]["outcome"], "invalid");
        assert_eq!(response["result"]["structuredContent"]["reason"], "invalid_input");
    }

    assert_eq!(
        Notification::query()
            .filter(Notification::user_id.eq(owner.id))
            .count()
            .await?,
        0
    );

    Ok(())
}

#[laravel::test(app = with_push_key)]
async fn confirmed_push_succeeds_even_when_other_phones_exceed_the_delivery_budget(
    app: Application,
) -> laravel::Result<()> {
    let owner = support::user("mixed-budget@example.com").await?;
    let fast_endpoint = support::apple_address("fast-phone-accepted");
    let slow_endpoint = support::apple_address("slow-phone-stalled");

    for endpoint in [&fast_endpoint, &slow_endpoint] {
        assert!(
            push::subscribe(
                &owner,
                Subscription {
                    endpoint,
                    p256dh: support::PHONE_KEY,
                    auth: support::PHONE_SECRET,
                }
            )
            .await?
        );
    }

    struct MixedTimingTransport {
        fast_endpoint: String,
    }

    impl PushTransport for MixedTimingTransport {
        fn send(&self, outgoing: Outgoing) -> Pin<Box<dyn Future<Output = Answer> + Send + '_>> {
            let is_fast = outgoing.endpoint.as_str() == self.fast_endpoint;
            Box::pin(async move {
                if is_fast {
                    Answer::Accepted
                } else {
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    Answer::ServerError(503)
                }
            })
        }
    }

    app.swap_as::<dyn PushTransport>(Arc::new(MixedTimingTransport { fast_endpoint }));

    let outcome = push::deliver(
        owner.id,
        &push::Message {
            title: "Claude",
            body: "Done",
            navigate: "https://os.example/inbox/1",
        },
        std::time::Duration::from_millis(80),
    )
    .await
    .expect("delivery finished");
    assert_eq!(outcome, push::Delivery::Sent);

    Ok(())
}
