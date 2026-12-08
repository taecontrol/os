mod support;

use std::time::Duration;

use app::models::User;
use app::push::{self, Subscription};
use laravel::config::database::ConnectionConfig;
use laravel::db::{Connection, DatabaseManager};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use support::{
    OTHER_PHONE_KEY, OTHER_PHONE_SECRET, PASSWORD, PHONE_KEY, PHONE_SECRET, apple_address, register_phone, sign_in,
    user,
};

const OFF_CURVE_KEY: &str = "BOTrmG4TsLCsUdjZp6CsJYp0u5arilItmLPo1_GCCnPa85zsHptOB2h7O7L0HKynUOFcQH0FNdlVmKLvqt2YJWQ";
const SHORT_SECRET: &str = "AAECAwQFBgcICQoLDA0O";

#[laravel::test]
async fn a_phone_registers_only_an_apple_address_with_keys_it_can_use(app: Application) -> laravel::Result<()> {
    user("ana@example.com").await?;
    let ana = sign_in(&app, "ana@example.com", PASSWORD).await;
    let register = |endpoint: &str, p256dh: &str, auth: &str| {
        let fields = json!({ "endpoint": endpoint, "p256dh": p256dh, "auth": auth });
        app.post("/push-subscriptions").with_cookies_from(&ana).json(fields)
    };

    let padded = format!("{PHONE_KEY}=");
    for (endpoint, p256dh) in [
        ("https://push.apple.com/synthetic-bare", PHONE_KEY),
        ("https://web.push.apple.com/synthetic-padded", padded.as_str()),
    ] {
        register(endpoint, p256dh, PHONE_SECRET).await.assert_no_content();
    }
    app.assert_database_count("push_subscriptions", 2).await;

    let address = apple_address("refused");
    for (field, endpoint, p256dh, auth) in [
        ("p256dh", address.as_str(), OFF_CURVE_KEY, PHONE_SECRET),
        ("auth", &address, PHONE_KEY, SHORT_SECRET),
        (
            "endpoint",
            "https://notpush.apple.com/synthetic-lookalike",
            PHONE_KEY,
            PHONE_SECRET,
        ),
        (
            "endpoint",
            "https://web.push.apple.com.example.net/synthetic",
            PHONE_KEY,
            PHONE_SECRET,
        ),
        (
            "endpoint",
            "http://web.push.apple.com/synthetic-plain",
            PHONE_KEY,
            PHONE_SECRET,
        ),
    ] {
        let others: Vec<&str> = ["endpoint", "p256dh", "auth"]
            .into_iter()
            .filter(|other| *other != field)
            .collect();
        register(endpoint, p256dh, auth)
            .await
            .assert_invalid(&[field])
            .assert_valid(&others);
        app.assert_database_count("push_subscriptions", 2).await;
    }

    Ok(())
}

#[laravel::test]
async fn a_phone_address_belongs_to_the_account_that_registered_it(app: Application) -> laravel::Result<()> {
    let owner = user("ana@example.com").await?;
    user("fran@example.com").await?;
    let ana = sign_in(&app, "ana@example.com", PASSWORD).await;
    let fran = sign_in(&app, "fran@example.com", PASSWORD).await;
    let kitchen = apple_address("kitchen");
    let unknown = apple_address("unknown");
    let held = async |signed_in: &TestResponse, endpoint: &str| {
        let check = app.post("/push-subscriptions/check").with_cookies_from(signed_in);
        check.json(json!({ "endpoint": endpoint })).await.json()
    };
    let ana_keeps_hers =
        json!({ "user_id": owner.id, "endpoint": kitchen, "p256dh": OTHER_PHONE_KEY, "auth": OTHER_PHONE_SECRET });

    register_phone(&app, &ana, &kitchen).await.assert_no_content();
    let renewed = json!({ "endpoint": kitchen, "p256dh": OTHER_PHONE_KEY, "auth": OTHER_PHONE_SECRET });
    app.post("/push-subscriptions")
        .with_cookies_from(&ana)
        .json(renewed)
        .await
        .assert_no_content();
    app.assert_database_count("push_subscriptions", 1).await;
    app.assert_database_has("push_subscriptions", ana_keeps_hers.clone())
        .await;

    assert_eq!(held(&fran, &kitchen).await, held(&fran, &unknown).await);
    assert_eq!(held(&fran, &kitchen).await, json!({ "held": false }));
    register_phone(&app, &fran, &kitchen)
        .await
        .assert_invalid(&["endpoint"]);
    for endpoint in [&kitchen, &unknown] {
        let removal = app.delete("/push-subscriptions").with_cookies_from(&fran);
        removal.json(json!({ "endpoint": endpoint })).await.assert_no_content();
    }
    app.assert_database_count("push_subscriptions", 1).await;
    app.assert_database_has("push_subscriptions", ana_keeps_hers.clone())
        .await;
    assert_eq!(held(&ana, &kitchen).await, json!({ "held": true }));

    let hall = apple_address("hall");
    register_phone(&app, &ana, &hall).await.assert_no_content();
    let removal = app.delete("/push-subscriptions").with_cookies_from(&ana);
    removal.json(json!({ "endpoint": hall })).await.assert_no_content();
    app.assert_database_missing("push_subscriptions", json!({ "endpoint": hall }))
        .await;
    app.assert_database_has("push_subscriptions", ana_keeps_hers).await;

    Ok(())
}

#[laravel::test]
async fn a_refused_form_keeps_the_phone_address_and_secret_out_of_the_session(app: Application) -> laravel::Result<()> {
    user("ana@example.com").await?;
    let ana = sign_in(&app, "ana@example.com", PASSWORD).await;
    let address = apple_address("flashed");

    let refused = app
        .post("/push-subscriptions")
        .with_cookies_from(&ana)
        .header("referer", "/")
        .form([
            ("endpoint", address.as_str()),
            ("p256dh", OFF_CURVE_KEY),
            ("auth", PHONE_SECRET),
            ("label", "Kitchen iPad"),
        ])
        .await;
    refused
        .assert_redirect()
        .assert_invalid(&["p256dh"])
        .assert_valid(&["endpoint", "auth"]);

    let old = refused.session("_old_input").cloned().unwrap_or_default();
    assert_eq!(old["label"], "Kitchen iPad", "harmless fields stay flashed");
    let next = app.get("/").with_cookies_from(&refused).await.text();
    for (field, value) in [("endpoint", address.as_str()), ("auth", PHONE_SECRET)] {
        assert!(old.get(field).is_none(), "the session keeps no {field}");
        assert!(!next.contains(value), "the next page carries no {field}");
    }
    app.assert_database_empty("push_subscriptions").await;

    Ok(())
}

fn race_database() -> Option<String> {
    let url = std::env::var("DATABASE_URL")
        .ok()
        .filter(|url| url.starts_with("postgres"))?;
    let (server, _) = url.rsplit_once('/')?;
    Some(format!("{server}/os_push_race"))
}

fn committing_each_write() -> Application {
    let Some(url) = race_database() else {
        return app::testing::create();
    };
    app::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "testing"),
            ("BCRYPT_ROUNDS", "4"),
            ("DB_CONNECTION", "postgres"),
            ("DATABASE_URL", url.as_str()),
        ])
        .create()
}

async fn waiting_on_a_lock(watcher: &Connection) -> laravel::Result<()> {
    let waiting =
        "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock'";
    for _ in 0..500 {
        let blocked = watcher.query(waiting).scalar::<i64>().await?.unwrap_or_default();
        if blocked > 0 {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Err(laravel::Error::msg(
        "the registration never waited for the password change",
    ))
}

#[laravel::test(app = committing_each_write)]
async fn a_registration_authorized_before_a_password_change_cannot_land_after_it(
    app: Application,
) -> laravel::Result<()> {
    let (Some(url), Ok(server)) = (race_database(), std::env::var("DATABASE_URL")) else {
        return Ok(());
    };
    let databases = app.resolve::<DatabaseManager>().await;
    let admin = databases.connect(ConnectionConfig::new(server))?;
    admin
        .query("DROP DATABASE IF EXISTS os_push_race WITH (FORCE)")
        .statement()
        .await?;
    admin.query("CREATE DATABASE os_push_race").statement().await?;
    app.command_args(["migrate", "--force"]).await.assert_successful();
    let before_the_change = user("ana@example.com").await?;
    let address = apple_address("racing");
    let phone = || Subscription {
        endpoint: &address,
        p256dh: PHONE_KEY,
        auth: PHONE_SECRET,
    };

    let changer = databases.connect(ConnectionConfig::new(url.clone()))?;
    let watcher = databases.connect(ConnectionConfig::new(url))?;
    let mut change = changer.begin().await?;
    change
        .query("UPDATE users SET password = 'replaced through a password link' WHERE id = $1")
        .bind(before_the_change.id)
        .statement()
        .await?;
    change
        .query("DELETE FROM push_subscriptions WHERE user_id = $1")
        .bind(before_the_change.id)
        .statement()
        .await?;

    let registration = push::subscribe(&before_the_change, phone());
    tokio::pin!(registration);
    let finished_without_waiting = tokio::select! {
        registered = &mut registration => Some(registered),
        waited = waiting_on_a_lock(&watcher) => { waited?; None }
    };
    change.commit().await?;
    let registered = match finished_without_waiting {
        Some(registered) => registered?,
        None => tokio::time::timeout(Duration::from_secs(5), registration)
            .await
            .map_err(|_| laravel::Error::msg("the registration never finished"))??,
    };
    assert!(!registered, "the stale registration is refused");
    app.assert_database_empty("push_subscriptions").await;

    let after_the_change = User::find_or_fail(before_the_change.id).await?;
    assert!(push::subscribe(&after_the_change, phone()).await?);
    app.assert_database_count("push_subscriptions", 1).await;

    Ok(())
}
