mod support;

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use app::agents;
use app::clients::Client;
use app::connections;
use app::grants::{self, GrantScope};
use app::models::AuthorizationCode;
use app::models::GrantMode;
use app::notifications;
use app::push::transport::{Answer, Outgoing, PushTransport};
use app::push::{self, Delivery, Message};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::config::database::ConnectionConfig;
use laravel::db::{self, AssertSqlSafe, DatabaseManager, values};
use laravel::model::create;
use laravel::testing::prelude::*;
use sha2::{Digest, Sha256};
use support::{CALLBACK, NEW_PASSWORD, VERIFIER, remember_cookie, sign_in, structured};

struct Accepting;

impl PushTransport for Accepting {
    fn send(&self, _: Outgoing) -> Pin<Box<dyn Future<Output = Answer> + Send + '_>> {
        Box::pin(async { Answer::Accepted })
    }
}

enum IsolatedPrimary {
    Sqlite(PathBuf),
    Postgres { admin_url: String, database: String },
}

fn push_key() -> &'static str {
    static KEY: OnceLock<String> = OnceLock::new();
    KEY.get_or_init(|| push::new_private_key().expect("a push key"))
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
                database: format!("os_replicas_{suffix}"),
            },
            _ => IsolatedPrimary::Sqlite(std::env::temp_dir().join(format!("os-replicas-{suffix}.sqlite"))),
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
    app::testing::shipping(Vec::new())
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .with_env(push::KEY_SETTING, push_key())
        .with_env("DB_CONNECTION", connection)
        .with_env("DATABASE_URL", primary)
        .with_env("DB_READ_HOSTS", replica)
        .with_env("DB_STICKY", "false")
        .create()
}

struct RemoveSqliteOnDrop(Option<PathBuf>);

impl Drop for RemoveSqliteOnDrop {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            for ext in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
            }
        }
    }
}

async fn cleanup_isolated_primary(app: &Application) {
    if let IsolatedPrimary::Postgres { admin_url, database } = primary_target()
        && let Ok(connection) = app
            .resolve::<DatabaseManager>()
            .await
            .connect(ConnectionConfig::new(admin_url.clone()))
    {
        let _ = connection
            .query(AssertSqlSafe(format!(
                "DROP DATABASE IF EXISTS {database} WITH (FORCE)"
            )))
            .statement()
            .await;
    }
}

#[laravel::test(app = behind_an_unreadable_replica)]
async fn credential_and_phone_checks_read_the_primary(app: Application) -> laravel::Result<()> {
    let _sqlite_cleanup = RemoveSqliteOnDrop(match primary_target() {
        IsolatedPrimary::Sqlite(path) => Some(path.clone()),
        IsolatedPrimary::Postgres { .. } => None,
    });
    let outcome: laravel::Result<()> = async {
        app.command("migrate:fresh --force").await.assert_successful();
        let owner = support::user("replicas@example.com").await?;

        let link = support::printed_link(&app, &["user:password-link", "replicas@example.com"]).await;
        app.get(&link).await.assert_inertia().component("auth/ChoosePassword");
        let chosen = support::choose(app.post(&link), NEW_PASSWORD).await;
        chosen.assert_authenticated().assert_redirect_to("/");

        let (remember, value) = remember_cookie(&chosen);
        app.get("/connect")
            .cookie(&remember, &value)
            .await
            .assert_authenticated()
            .assert_inertia()
            .component("Guide");

        let signed_in = sign_in(&app, "replicas@example.com", NEW_PASSWORD).await;
        signed_in.assert_authenticated().assert_redirect_to("/");
        let (login_remember, login_value) = remember_cookie(&signed_in);
        app.get("/connect")
            .cookie(&login_remember, &login_value)
            .await
            .assert_authenticated()
            .assert_inertia()
            .component("Guide");

        let issued = support::connection(&owner, Client::ClaudeAi, 30).await?;
        assert_eq!(support::mcp(&app, &issued.token).await, StatusCode::OK);

        let code = "synthetic-authorization-code-for-replica-routing";
        create!(AuthorizationCode {
            user_id: owner.id,
            hash: connections::fingerprint(code),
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

        for capability in [notifications::SEND, agents::CREATE] {
            grants::set(
                owner.id,
                issued.connection_id,
                capability,
                GrantScope::Installation,
                GrantMode::Allow,
            )
            .await?;
        }
        let (_, created) = support::call_tool(&app, &issued.token, "create_agent", json!({ "name": "Scout" })).await;
        assert_eq!(structured(&created)["outcome"], "created");
        let (_, duplicate) = support::call_tool(&app, &issued.token, "create_agent", json!({ "name": "scout" })).await;
        assert_eq!(structured(&duplicate)["reason"], "already_exists");
        let (_, listed) = support::call_tool(&app, &issued.token, "list_agents", json!({})).await;
        assert_eq!(structured(&listed)["agents"], json!(["Scout"]));
        let (_, typo) = support::call_tool(&app, &issued.token, "list_agents", json!({ "agent": "Scuot" })).await;
        assert_eq!(structured(&typo)["valid_names"], json!(["Scout"]));

        Ok(())
    }
    .await;

    cleanup_isolated_primary(&app).await;
    outcome
}
