mod support;

use app::models::User;
use laravel::model::create;
use laravel::testing::prelude::*;
use support::{NEW_PASSWORD, PASSWORD, account, choose, printed_link, remember_cookie, session_cookie, sign_in};

#[laravel::test]
async fn the_console_stores_and_finds_the_canonical_address(app: Application) {
    printed_link(&app, &["user:create", "  Ana@Example.COM ", "Ana"]).await;
    app.assert_database_count("users", 1).await;
    app.assert_database_has("users", json!({ "email": "ana@example.com" }))
        .await;

    app.command_args(["user:create", "ANA@example.com", "Ana"])
        .await
        .assert_failed()
        .assert_error_output_contains("Run `user:password-link ana@example.com`");

    let link = printed_link(&app, &["user:password-link", " Ana@Example.com "]).await;
    app.get(&link)
        .await
        .assert_inertia()
        .component("auth/ChoosePassword")
        .equals("email", "ana@example.com");

    app.command_args(["user:create", "ana at example.com", "Ana"])
        .await
        .assert_failed();
    app.assert_database_count("users", 1).await;
}

#[laravel::test]
async fn deleting_and_recreating_an_email_keeps_the_accounts_apart(app: Application) -> laravel::Result<()> {
    create!(User {
        name: "Ana",
        email: "ana@example.com",
        password: PASSWORD
    })
    .await?;
    create!(User {
        name: "Bea",
        email: "bea@example.com",
        password: PASSWORD
    })
    .await?;
    let old_ana = sign_in(&app, "ana@example.com", PASSWORD).await;
    let bea = sign_in(&app, "bea@example.com", PASSWORD).await;
    let old_link = printed_link(&app, &["user:password-link", "ana@example.com"]).await;

    app.command_args(["user:delete", " ANA@Example.com "])
        .await
        .assert_failed()
        .assert_error_output_contains("Nothing was deleted.");
    let ana_home = account(app.get("/").with_cookies_from(&old_ana)).await;
    assert_eq!(ana_home.as_deref(), Some("ana@example.com"));

    app.command_args(["user:delete", " ANA@Example.com ", "--force"])
        .await
        .assert_successful();
    let (session, value) = session_cookie(&old_ana);
    assert_eq!(account(app.get("/").cookie(&session, &value)).await, None);
    let bea_home = account(app.get("/").with_cookies_from(&bea)).await;
    assert_eq!(bea_home.as_deref(), Some("bea@example.com"));
    sign_in(&app, "bea@example.com", PASSWORD).await.assert_authenticated();

    app.command_args(["user:delete", "ana@example.com", "--force"])
        .await
        .assert_failed();
    app.command_args(["user:password-link", "ana@example.com"])
        .await
        .assert_failed();

    let link = printed_link(&app, &["user:create", "ana@example.com", "Ana"]).await;
    choose(app.post(&link), NEW_PASSWORD).await.assert_authenticated();

    assert_eq!(account(app.get("/").with_cookies_from(&old_ana)).await, None);
    let (remember, value) = remember_cookie(&old_ana);
    assert_eq!(account(app.get("/").cookie(&remember, &value)).await, None);
    app.get(&old_link).await.assert_inertia().component("auth/DeadLink");
    choose(app.post(&old_link), PASSWORD)
        .await
        .assert_inertia()
        .component("auth/DeadLink");
    sign_in(&app, "ana@example.com", PASSWORD).await.assert_guest();

    let new_ana = sign_in(&app, "ana@example.com", NEW_PASSWORD).await;
    let new_home = account(app.get("/").with_cookies_from(&new_ana)).await;
    assert_eq!(new_home.as_deref(), Some("ana@example.com"));

    Ok(())
}

#[laravel::test]
async fn seeding_an_installation_creates_no_account(app: Application) {
    let seeded = app.command("db:seed").await;
    if !seeded.error_output().contains("there are no seeders") {
        seeded.assert_successful();
    }
    app.assert_database_empty("users").await;
}
