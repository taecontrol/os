mod support;

use app::clients::Client;
use laravel::testing::prelude::*;
use support::{
    NEW_PASSWORD, PASSWORD, PHONE_KEY, PHONE_SECRET, account, apple_address, approval, authorization, choose,
    connection, discover, mcp, printed_link, register_phone, remember_cookie, session_cookie, sign_in, user,
    with_agents,
};

#[laravel::test(app = with_agents)]
async fn the_forms_refuse_cross_site_requests(app: Application) -> laravel::Result<()> {
    let ana = user("ana@example.com").await?;
    let signed_in = sign_in(&app, "ana@example.com", PASSWORD).await;
    let link = printed_link(&app, &["user:password-link", "ana@example.com"]).await;

    app.post("/login")
        .header("sec-fetch-site", "cross-site")
        .form([("email", "ana@example.com"), ("password", PASSWORD)])
        .await
        .assert_status(403)
        .assert_header("x-csrf-error", "token-mismatch");

    app.post("/logout")
        .header("sec-fetch-site", "cross-site")
        .with_cookies_from(&signed_in)
        .await
        .assert_status(403)
        .assert_header("x-csrf-error", "token-mismatch");
    let home = account(app.get("/").with_cookies_from(&signed_in)).await;
    assert_eq!(home.as_deref(), Some("ana@example.com"));

    choose(app.post(&link).header("sec-fetch-site", "cross-site"), NEW_PASSWORD)
        .await
        .assert_status(403)
        .assert_header("x-csrf-error", "token-mismatch");
    sign_in(&app, "ana@example.com", PASSWORD).await.assert_authenticated();
    app.get(&link).await.assert_inertia().component("auth/ChoosePassword");

    let consent = app.get(authorization(&discover(&app).await, &[]));
    let (action, form) = approval(&consent.with_cookies_from(&signed_in).await);
    let forged = app.post(&action).header("sec-fetch-site", "cross-site");
    let forged = forged.with_cookies_from(&signed_in).form(form).await;
    forged
        .assert_status(403)
        .assert_header("x-csrf-error", "token-mismatch");
    app.assert_database_empty("authorization_codes").await;

    let live = connection(&ana, Client::Codex, 7).await?;
    app.post(format!("/connections/{}/revocation", live.connection_id))
        .header("sec-fetch-site", "cross-site")
        .with_cookies_from(&signed_in)
        .await
        .assert_status(403)
        .assert_header("x-csrf-error", "token-mismatch");
    assert_eq!(mcp(&app, &live.token).await, StatusCode::OK);

    Ok(())
}

#[laravel::test]
async fn every_credential_failure_gets_the_same_answer(app: Application) -> laravel::Result<()> {
    user("ana@example.com").await?;
    printed_link(&app, &["user:create", "cai@example.com", "Cai"]).await;

    let wrong = sign_in(&app, "ana@example.com", NEW_PASSWORD).await;
    let unknown = sign_in(&app, "nobody@example.com", PASSWORD).await;
    let unactivated = sign_in(&app, "cai@example.com", PASSWORD).await;

    for response in [&wrong, &unknown, &unactivated] {
        response
            .assert_guest()
            .assert_invalid_messages(&[("credentials", "The email or password is incorrect.")]);
        assert_eq!(response.session("errors"), wrong.session("errors"));
    }

    Ok(())
}

#[laravel::test]
async fn the_server_decides_when_someone_may_try_again(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    user("ana@example.com").await?;
    user("bea@example.com").await?;

    for email in [
        "ana@example.com",
        "ANA@example.com",
        "ana@example.com",
        "Ana@Example.com",
        "ana@example.com",
    ] {
        sign_in(&app, email, NEW_PASSWORD)
            .await
            .assert_invalid(&["credentials"]);
    }
    sign_in(&app, "ana@example.com", PASSWORD)
        .await
        .assert_guest()
        .assert_invalid_messages(&[("throttle", "Too many attempts. Try again in 12 seconds.")]);

    sign_in(&app, "bea@example.com", PASSWORD).await.assert_authenticated();
    app.post("/login")
        .with_ip([203, 0, 113, 7])
        .form([("email", "ana@example.com"), ("password", PASSWORD)])
        .await
        .assert_authenticated();

    app.travel(11.seconds());
    sign_in(&app, "ana@example.com", PASSWORD)
        .await
        .assert_guest()
        .assert_invalid_messages(&[("throttle", "Too many attempts. Try again in 1 second.")]);

    app.travel(1.second());
    sign_in(&app, "ana@example.com", PASSWORD).await.assert_authenticated();

    for _ in 0..5 {
        sign_in(&app, "ana@example.com", NEW_PASSWORD)
            .await
            .assert_invalid(&["credentials"]);
    }
    sign_in(&app, "ana@example.com", PASSWORD)
        .await
        .assert_invalid(&["throttle"]);

    Ok(())
}

#[laravel::test]
async fn a_remembered_sign_in_lasts_four_hundred_days(app: Application) -> laravel::Result<()> {
    user("ana@example.com").await?;
    let signed_in = sign_in(&app, "ana@example.com", PASSWORD).await;
    let (remember, value) = remember_cookie(&signed_in);

    let home = account(app.get("/").cookie(&remember, &value)).await;
    assert_eq!(home.as_deref(), Some("ana@example.com"));

    app.travel(399.days());
    let home = account(app.get("/").with_cookies_from(&signed_in)).await;
    assert_eq!(home.as_deref(), Some("ana@example.com"));

    app.travel(2.days());
    assert_eq!(account(app.get("/").with_cookies_from(&signed_in)).await, None);

    Ok(())
}

#[laravel::test]
async fn signing_out_and_changing_the_password_decide_which_devices_keep_access(
    app: Application,
) -> laravel::Result<()> {
    let ana = user("ana@example.com").await?;
    user("bea@example.com").await?;
    let first = sign_in(&app, "ana@example.com", PASSWORD).await;
    let second = sign_in(&app, "ana@example.com", PASSWORD).await;
    let bea = sign_in(&app, "bea@example.com", PASSWORD).await;
    let (ana_phone, ana_tablet, bea_phone) = (
        apple_address("ana-phone"),
        apple_address("ana-tablet"),
        apple_address("bea-phone"),
    );
    let phones = async |owner: i64, endpoints: &[&String]| {
        app.assert_database_count("push_subscriptions", endpoints.len() as u64 + 1)
            .await;
        for endpoint in endpoints {
            app.assert_database_has("push_subscriptions", json!({ "user_id": owner, "endpoint": endpoint }))
                .await;
        }
        app.assert_database_has("push_subscriptions", json!({ "endpoint": bea_phone }))
            .await;
    };
    for (signed_in, endpoint) in [(&first, &ana_phone), (&second, &ana_tablet), (&bea, &bea_phone)] {
        register_phone(&app, signed_in, endpoint).await.assert_no_content();
    }

    assert!(
        app.get("/")
            .with_cookies_from(&first)
            .await
            .assert_inertia()
            .component("Home")
            .page()
            .encrypt_history,
        "Home asks the browser to encrypt its history"
    );

    let signed_out = app.post("/logout").with_cookies_from(&first).follow_redirects().await;
    signed_out.assert_guest();
    assert!(
        signed_out.assert_inertia().component("auth/Login").page().clear_history,
        "the page after signing out asks the browser to clear its history"
    );

    let (session, value) = session_cookie(&first);
    assert_eq!(account(app.get("/").cookie(&session, &value)).await, None);
    for response in [&first, &second] {
        let (remember, value) = remember_cookie(response);
        assert_eq!(account(app.get("/").cookie(&remember, &value)).await, None);
    }
    let (session, value) = session_cookie(&second);
    let still = account(app.get("/").cookie(&session, &value)).await;
    assert_eq!(still.as_deref(), Some("ana@example.com"));
    phones(ana.id, &[&ana_phone, &ana_tablet]).await;

    let first = sign_in(&app, "ana@example.com", PASSWORD).await;
    app.post("/logout")
        .with_cookies_from(&first)
        .form([("endpoint", ana_phone.as_str())])
        .await
        .assert_redirect();
    phones(ana.id, &[&ana_tablet]).await;

    let first = sign_in(&app, "ana@example.com", PASSWORD).await;
    register_phone(&app, &first, &ana_phone).await.assert_no_content();
    phones(ana.id, &[&ana_phone, &ana_tablet]).await;
    let link = printed_link(&app, &["user:password-link", "ana@example.com"]).await;
    let third = choose(app.post(&link), NEW_PASSWORD).await;
    phones(ana.id, &[]).await;

    assert_eq!(account(app.get("/").with_cookies_from(&first)).await, None);
    assert_eq!(account(app.get("/").with_cookies_from(&second)).await, None);
    let own = account(app.get("/").with_cookies_from(&third)).await;
    assert_eq!(own.as_deref(), Some("ana@example.com"));

    Ok(())
}

#[laravel::test(app = with_agents)]
async fn the_phone_routes_answer_only_the_browser_of_a_signed_in_user(app: Application) -> laravel::Result<()> {
    let ana = user("ana@example.com").await?;
    let signed_in = sign_in(&app, "ana@example.com", PASSWORD).await;
    let agent = connection(&ana, Client::Codex, 7).await?;
    let (kept, new) = (apple_address("kept"), apple_address("new"));
    register_phone(&app, &signed_in, &kept).await.assert_no_content();
    let check = || app.post("/push-subscriptions/check").json(json!({ "endpoint": kept }));

    let requests = || {
        let registration = json!({ "endpoint": new, "p256dh": PHONE_KEY, "auth": PHONE_SECRET });
        [
            app.post("/push-subscriptions").json(registration),
            check(),
            app.delete("/push-subscriptions").json(json!({ "endpoint": kept })),
        ]
    };
    for request in requests() {
        request.await.assert_unauthorized();
    }
    for request in requests() {
        request.token(&agent.token).await.assert_unauthorized();
    }
    for request in requests() {
        let forged = request
            .header("sec-fetch-site", "cross-site")
            .with_cookies_from(&signed_in);
        forged
            .await
            .assert_status(403)
            .assert_header("x-csrf-error", "token-mismatch");
    }
    check()
        .with_cookies_from(&signed_in)
        .await
        .assert_ok()
        .assert_json(json!({ "held": true }));
    app.assert_database_has("push_subscriptions", json!({ "user_id": ana.id, "endpoint": kept }))
        .await;
    app.assert_database_count("push_subscriptions", 1).await;
    assert_eq!(mcp(&app, &agent.token).await, StatusCode::OK);

    Ok(())
}
