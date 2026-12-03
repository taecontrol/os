mod support;

use app::clients::Client;
use laravel::testing::prelude::*;
use sha2::{Digest, Sha256};
use support::{
    CALLBACK, PASSWORD, VERIFIER, access_token, approval, authorization, authorize, callback, connect, connection,
    discover, exchange, listed, mcp, refused_with, sign_in, user, with_agents,
};

fn sorted(fields: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut fields: Vec<_> = fields
        .iter()
        .map(|(field, value)| (field.to_string(), value.to_string()))
        .collect();
    fields.sort();
    fields
}

#[laravel::test(app = with_agents)]
async fn the_oauth_endpoints_refuse_repeated_parameters_except_resource(app: Application) -> laravel::Result<()> {
    user("ana@example.com").await?;
    let ana = sign_in(&app, "ana@example.com", PASSWORD).await;
    let endpoints = discover(&app).await;
    let (issuer, resource) = (endpoints.issuer.as_str(), endpoints.resource.as_str());
    let consent = |extra: &[(&str, &str)]| app.get(authorization(&endpoints, extra)).with_cookies_from(&ana);

    for extra in [&[][..], &[("state", "one")], &[("resource", resource)]] {
        consent(extra).await.assert_inertia().component("oauth/Consent");
    }
    for extra in [&[("client_id", Client::Codex.id())][..], &[("redirect_uri", CALLBACK)]] {
        consent(extra)
            .await
            .assert_bad_request()
            .assert_inertia()
            .component("oauth/Refused");
    }
    let repeated = consent(&[("state", "one"), ("state", "two")]).await;
    let invalid_request = sorted(&[("error", "invalid_request"), ("iss", issuer)]);
    assert_eq!(callback(&repeated), invalid_request);
    let foreign = consent(&[("state", "one"), ("resource", "https://elsewhere.example/mcp")]).await;
    let invalid_target = sorted(&[("error", "invalid_target"), ("state", "one"), ("iss", issuer)]);
    assert_eq!(callback(&foreign), invalid_target);

    let (action, mut form) = approval(&consent(&[("state", "one")]).await);
    form.push(("state".to_owned(), "two".to_owned()));
    let posted = app.post(&action).with_cookies_from(&ana).form(form).await;
    assert!(callback(&posted) == invalid_request, "consent refuses a doubled state");
    app.assert_database_empty("authorization_codes").await;

    let code = authorize(&app, &ana).await;
    let doubled = exchange(&app, &code, VERIFIER, &[("scope", "mcp"), ("scope", "mcp")]).await;
    assert!(refused_with(&doubled, "invalid_request"));
    app.assert_database_empty("connections").await;
    assert_eq!(mcp(&app, &connect(&app, &ana).await).await, StatusCode::OK);

    Ok(())
}

#[laravel::test(app = with_agents)]
async fn a_valid_retry_after_the_code_expires_still_retires_its_token(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    user("ana@example.com").await?;
    let ana = sign_in(&app, "ana@example.com", PASSWORD).await;
    let code = authorize(&app, &ana).await;
    let unused = authorize(&app, &ana).await;
    let token = access_token(&exchange(&app, &code, VERIFIER, &[]).await);
    let digest = |secret: &str| -> String {
        Sha256::digest(secret)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    app.assert_database_has("authorization_codes", json!({ "hash": digest(&code) }))
        .await;
    app.assert_database_has("agent_tokens", json!({ "hash": digest(&token) }))
        .await;
    assert_eq!(mcp(&app, &token).await, StatusCode::OK);

    app.travel(6.minutes());
    let misidentified = exchange(&app, &code, "another-synthetic-verifier-that-never-matched", &[]).await;
    assert!(refused_with(&misidentified, "invalid_grant"));
    assert_eq!(mcp(&app, &token).await, StatusCode::OK);
    let retried = exchange(&app, &code, VERIFIER, &[]).await;
    assert!(refused_with(&retried, "invalid_grant"));
    app.assert_database_count("connections", 1).await;
    assert_eq!(mcp(&app, &token).await, StatusCode::UNAUTHORIZED);
    let late = exchange(&app, &unused, VERIFIER, &[]).await;
    assert!(refused_with(&late, "invalid_grant"));
    app.assert_database_count("connections", 1).await;

    Ok(())
}

#[laravel::test(app = with_agents)]
async fn the_connections_page_shows_the_access_an_agent_request_gets(app: Application) -> laravel::Result<()> {
    let owner = user("ana@example.com").await?;
    let ana = sign_in(&app, "ana@example.com", PASSWORD).await;
    let expired = connection(&owner, Client::Codex, 7).await?;
    app.travel(8.days());
    let active = connection(&owner, Client::Codex, 90).await?;
    let blocked = connection(&owner, Client::ClaudeCode, 90).await?;
    let revoked = connection(&owner, Client::ClaudeAi, 90).await?;
    let revocation = format!("/connections/{}/revocation", revoked.connection_id);
    app.post(revocation).with_cookies_from(&ana).await.assert_redirect();

    let rows = listed(&app, &ana).await;
    for (issued, expected) in [
        (active, "active"),
        (expired, "ended"),
        (blocked, "blocked"),
        (revoked, "revoked"),
    ] {
        let row = rows.iter().find(|row| row["id"] == issued.connection_id);
        assert_eq!(row.map(|row| &row["liveness"]), Some(&json!(expected)));
        let admitted = mcp(&app, &issued.token).await == StatusCode::OK;
        assert_eq!(admitted, expected == "active", "{expected}: /mcp disagrees");
    }

    Ok(())
}

#[laravel::test(app = with_agents)]
async fn consent_seen_by_one_account_asks_the_account_that_posts_it(app: Application) -> laravel::Result<()> {
    user("ana@example.com").await?;
    user("bea@example.com").await?;
    let ana = sign_in(&app, "ana@example.com", PASSWORD).await;
    let bea = sign_in(&app, "bea@example.com", PASSWORD).await;
    let endpoints = discover(&app).await;

    let (action, form) = approval(&app.get(authorization(&endpoints, &[])).with_cookies_from(&ana).await);
    let posted = app.post(&action).with_cookies_from(&bea).form(form).await;
    let again = posted.header("location").unwrap_or_default();
    let asks_again = posted.status() == StatusCode::SEE_OTHER && again.starts_with(&endpoints.authorize);
    assert!(asks_again, "the post sends the browser back to consent");
    let page = app.get(again).with_cookies_from(&bea).await;
    page.assert_inertia()
        .component("oauth/Consent")
        .equals("email", "bea@example.com");
    app.assert_database_empty("authorization_codes").await;

    Ok(())
}
