mod support;

use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;
use std::time::Duration;

use app::agents;
use app::clients::Client;
use app::models::AuthorizationCode;
use app::push::transport::{Answer, Outgoing, PushTransport};
use app::push::{self, Delivery, Message};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::db::{self, values};
use laravel::model::create;
use laravel::testing::prelude::*;
use sha2::{Digest, Sha256};
use support::{CALLBACK, NEW_PASSWORD, VERIFIER};

struct Accepting;

impl PushTransport for Accepting {
    fn send(&self, _: Outgoing) -> Pin<Box<dyn Future<Output = Answer> + Send + '_>> {
        Box::pin(async { Answer::Accepted })
    }
}

fn push_key() -> &'static str {
    static KEY: OnceLock<String> = OnceLock::new();
    KEY.get_or_init(|| push::new_private_key().expect("a push key"))
}

fn behind_an_unreadable_replica() -> Application {
    let (connection, primary, replica) = match std::env::var("DATABASE_URL") {
        Ok(url) if url.starts_with("postgres") => {
            let base = url.rsplit_once('/').map_or(url.as_str(), |(base, _)| base);
            (
                "postgres",
                format!("{base}/os_replicas_primary"),
                format!("{base}/os_replicas_never_created"),
            )
        }
        _ => (
            "sqlite",
            "sqlite://storage/app/replicas-primary.sqlite?mode=rwc".to_owned(),
            "sqlite://storage/app/replicas-never-created.sqlite?mode=ro".to_owned(),
        ),
    };
    app::testing::shipping(Vec::new())
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .with_env(push::KEY_SETTING, push_key())
        .with_env("DB_CONNECTION", connection)
        .with_env("DATABASE_URL", primary)
        .with_env("DB_READ_HOSTS", replica)
        .create()
}

#[laravel::test(app = behind_an_unreadable_replica)]
async fn credential_and_phone_checks_read_the_primary(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let owner = support::user("replicas@example.com").await?;

    let link = support::printed_link(&app, &["user:password-link", "replicas@example.com"]).await;
    app.get(&link).await.assert_inertia().component("auth/ChoosePassword");
    support::choose(app.post(&link), NEW_PASSWORD)
        .await
        .assert_authenticated()
        .assert_redirect_to("/");

    let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
    assert_eq!(support::mcp(&app, &issued.token).await, StatusCode::OK);

    let code = "synthetic-authorization-code-for-replica-routing";
    create!(AuthorizationCode {
        user_id: owner.id,
        hash: agents::fingerprint(code),
        client: Client::ClaudeAi,
        redirect_uri: CALLBACK,
        code_challenge: URL_SAFE_NO_PAD.encode(Sha256::digest(VERIFIER)),
        connection_name: "Claude",
        lifetime_days: 30_i16,
        expires_at: laravel::now().timestamp() + Duration::from_secs(60),
    })
    .await?;
    let redeemed = support::exchange(&app, code, VERIFIER, &[]).await;
    redeemed.assert_ok();
    let token = support::access_token(&redeemed);
    assert_eq!(support::mcp(&app, &token).await, StatusCode::OK);
    let replayed = support::exchange(&app, code, VERIFIER, &[]).await;
    assert!(support::refused_with(&replayed, "invalid_grant"));
    assert_eq!(support::mcp(&app, &token).await, StatusCode::UNAUTHORIZED);

    let endpoint = support::apple_address("replica-phone");
    let now = laravel::now().timestamp();
    db::table("push_subscriptions")
        .insert(values! {
            user_id: owner.id,
            endpoint: &endpoint,
            p256dh: support::PHONE_KEY,
            auth: support::PHONE_SECRET,
            revision: 1_i64,
            created_at: now,
            updated_at: now,
        })
        .await?;
    assert!(push::holds(owner.id, &endpoint).await?);
    app.swap_as::<dyn PushTransport>(std::sync::Arc::new(Accepting));
    let message = Message {
        title: "Claude",
        body: "Build green",
        navigate: "https://os.example/inbox",
    };
    assert_eq!(
        push::deliver(owner.id, &message, Duration::from_secs(5)).await,
        Ok(Delivery::Sent)
    );

    Ok(())
}
