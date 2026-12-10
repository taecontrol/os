#![allow(dead_code)]

pub mod probe;

use app::clients::Client;
use app::connections::{self, Approval, Issued};
use app::models::{AuditEntry, User};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::testing::{TestRequest, TestResponse};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const PASSWORD: &str = "violet kayak under the pier";
pub const NEW_PASSWORD: &str = "seven lanterns drift north";
pub const CALLBACK: &str = "https://claude.ai/api/mcp/auth_callback";
pub const VERIFIER: &str = "synthetic-verifier-for-protocol-tests-0123456789";
pub const PHONE_KEY: &str = "BOTrmG4TsLCsUdjZp6CsJYp0u5arilItmLPo1_GCCnPa85zsHptOB2h7O7L0HKynUOFcQH0FNdlVmKLvqt2YJWU";
pub const OTHER_PHONE_KEY: &str =
    "BDmkAWLLohuuGLUq_7INCDbCLN5H6ugeDTR2Wy700l08VbiumKwl3mFctKJT5v1yW7Ex12lKGd6kYYT93x7gePc";
pub const PHONE_SECRET: &str = "AAECAwQFBgcICQoLDA0ODw";
pub const OTHER_PHONE_SECRET: &str = "ZGVmZ2hpamtsbW5vcHFycw";

pub fn with_agents() -> Application {
    app::testing::configure()
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .create()
}

pub fn with_probe() -> Application {
    app::testing::configure_shipping(vec![probe::module()])
        .with_env("MODULES", "probe")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .create()
}

pub fn race_app(database: &str) -> Application {
    let (connection, url) = match std::env::var("DATABASE_URL") {
        Ok(url) if url.starts_with("postgres") => {
            let base = url.rsplit_once('/').map_or(url.as_str(), |(base, _)| base);
            ("postgres", format!("{base}/os_{database}_race"))
        }
        _ => (
            "sqlite",
            format!("sqlite://storage/app/{database}-race.sqlite?mode=rwc"),
        ),
    };
    app::testing::shipping(vec![probe::module()])
        .with_env("MODULES", "probe")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .with_env("DB_CONNECTION", connection)
        .with_env("DATABASE_URL", url)
        .create()
}

pub async fn user(email: &str) -> laravel::Result<User> {
    create!(User {
        name: "Synthetic",
        email: email,
        password: PASSWORD
    })
    .await
}

pub async fn printed_link(app: &Application, arguments: &[&str]) -> String {
    let command = app.command_args(arguments).await;
    command.assert_successful();
    command.output().trim().to_owned()
}

pub fn apple_address(phone: &str) -> String {
    format!("https://web.push.apple.com/synthetic-{phone}")
}

pub async fn register_phone(app: &Application, signed_in: &TestResponse, endpoint: &str) -> TestResponse {
    let keys = json!({ "endpoint": endpoint, "p256dh": PHONE_KEY, "auth": PHONE_SECRET });
    app.post("/push-subscriptions")
        .with_cookies_from(signed_in)
        .json(keys)
        .await
}

pub async fn sign_in(app: &Application, email: &str, password: &str) -> TestResponse {
    app.post("/login")
        .form([("email", email), ("password", password)])
        .await
}

pub async fn choose(request: TestRequest, password: &str) -> TestResponse {
    request
        .form([("password", password), ("password_confirmation", password)])
        .await
}

pub fn session_cookie(response: &TestResponse) -> (String, String) {
    let name = laravel::config().session.cookie.clone();
    let value = response.cookie(&name).expect("the response sets the session cookie");
    (name, value)
}

pub fn remember_cookie(response: &TestResponse) -> (String, String) {
    let value = response
        .cookie("remember_web")
        .expect("the response sets the remember cookie");
    ("remember_web".to_owned(), value)
}

pub async fn account(request: TestRequest) -> Option<String> {
    let response = request.await;
    if response.status().is_redirection() {
        response.assert_redirect_to("/login");
        return None;
    }
    let page = response.assert_inertia();
    page.component("Home");
    page.prop("email").and_then(|email| email.as_str()).map(str::to_owned)
}

pub struct Endpoints {
    pub issuer: String,
    pub resource: String,
    pub authorize: String,
    pub token: String,
}

pub async fn discover(app: &Application) -> Endpoints {
    let challenge = app.post("/mcp").await;
    let header = challenge.assert_unauthorized().header("www-authenticate");
    let protected = app
        .get(header.and_then(|header| header.split('"').nth(1)).unwrap_or_default())
        .await
        .json();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let issuer = text(&protected["authorization_servers"][0]);
    let server = app
        .get(format!("{issuer}/.well-known/oauth-authorization-server"))
        .await
        .json();
    Endpoints {
        resource: text(&protected["resource"]),
        authorize: text(&server["authorization_endpoint"]),
        token: text(&server["token_endpoint"]),
        issuer,
    }
}

fn encode(fields: &[(&str, &str)], extra: &[(&str, &str)]) -> String {
    let mut encoded = form_urlencoded::Serializer::new(String::new());
    encoded.extend_pairs(fields).extend_pairs(extra).finish()
}

pub fn authorization_for(endpoints: &Endpoints, client: Client, redirect_uri: &str, extra: &[(&str, &str)]) -> String {
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(VERIFIER));
    let fields = [
        ("response_type", "code"),
        ("client_id", client.id()),
        ("redirect_uri", redirect_uri),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("resource", &endpoints.resource),
    ];
    format!("{}?{}", endpoints.authorize, encode(&fields, extra))
}

pub fn authorization(endpoints: &Endpoints, extra: &[(&str, &str)]) -> String {
    authorization_for(endpoints, Client::ClaudeAi, CALLBACK, extra)
}

pub fn approval(consent: &TestResponse) -> (String, Vec<(String, String)>) {
    let page = consent.assert_inertia();
    let prop = |path: &str| page.prop(path).cloned().unwrap_or_default();
    let mut form: Vec<(String, String)> = serde_json::from_value(prop("fields")).unwrap_or_default();
    for (field, value) in [
        ("account", prop("account").to_string()),
        ("name", "Synthetic agent".to_owned()),
        ("lifetime", "7".to_owned()),
        ("decision", "approve".to_owned()),
    ] {
        form.push((field.to_owned(), value));
    }
    (prop("action").as_str().unwrap_or_default().to_owned(), form)
}

pub fn callback_for(response: &TestResponse, redirect_uri: &str) -> Vec<(String, String)> {
    let location = response
        .header("location")
        .and_then(|location| location.strip_prefix(redirect_uri));
    let query = location.and_then(|rest| rest.strip_prefix('?')).unwrap_or_default();
    let mut fields: Vec<(String, String)> = form_urlencoded::parse(query.as_bytes()).into_owned().collect();
    fields.sort();
    fields
}

pub fn callback(response: &TestResponse) -> Vec<(String, String)> {
    callback_for(response, CALLBACK)
}

pub async fn authorize(app: &Application, signed_in: &TestResponse) -> String {
    let consent = app
        .get(authorization(&discover(app).await, &[]))
        .with_cookies_from(signed_in)
        .await;
    let (action, form) = approval(&consent);
    let approved = app.post(action).with_cookies_from(signed_in).form(form).await;
    let code = callback(&approved)
        .into_iter()
        .find_map(|(field, value)| (field == "code").then_some(value));
    code.expect("approving the consent page redirects to the callback with a code")
}

pub async fn exchange_for(
    app: &Application,
    client: Client,
    redirect_uri: &str,
    code: &str,
    verifier: &str,
    extra: &[(&str, &str)],
) -> TestResponse {
    let endpoints = discover(app).await;
    let fields = [
        ("grant_type", "authorization_code"),
        ("client_id", client.id()),
        ("redirect_uri", redirect_uri),
        ("code", code),
        ("code_verifier", verifier),
        ("resource", &endpoints.resource),
    ];
    let request = app
        .post(&endpoints.token)
        .header("content-type", "application/x-www-form-urlencoded");
    request.body(encode(&fields, extra)).await
}

pub async fn exchange(app: &Application, code: &str, verifier: &str, extra: &[(&str, &str)]) -> TestResponse {
    exchange_for(app, Client::ClaudeAi, CALLBACK, code, verifier, extra).await
}

pub fn refused_with(response: &TestResponse, error: &str) -> bool {
    response.status() == StatusCode::BAD_REQUEST && response.json()["error"] == error
}

pub fn access_token(response: &TestResponse) -> String {
    assert!(response.status() == StatusCode::OK, "the token endpoint issues a token");
    response.json()["access_token"].as_str().unwrap_or_default().to_owned()
}

pub async fn connect(app: &Application, signed_in: &TestResponse) -> String {
    let code = authorize(app, signed_in).await;
    access_token(&exchange(app, &code, VERIFIER, &[]).await)
}

pub async fn connection(owner: &User, client: Client, lifetime_days: i16) -> laravel::Result<Issued> {
    let name = "Synthetic agent".to_owned();
    connections::connect(
        owner.id,
        Approval {
            client,
            name,
            lifetime_days,
        },
    )
    .await
}

pub async fn listed(app: &Application, signed_in: &TestResponse) -> Vec<Value> {
    let page = app.get("/connections").with_cookies_from(signed_in).await;
    let rows = page.assert_inertia().prop("connections").cloned();
    rows.and_then(|rows| rows.as_array().cloned()).unwrap_or_default()
}

pub async fn mcp(app: &Application, token: &str) -> StatusCode {
    let request = app.post("/mcp").token(token).header("content-type", "application/json");
    let request = request.header("accept", "application/json, text/event-stream");
    request
        .body(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#)
        .await
        .status()
}

pub async fn rpc(app: &Application, token: &str, body: Value) -> (StatusCode, Value) {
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

pub async fn tool_names(app: &Application, token: &str) -> Vec<String> {
    let (status, json) = rpc(app, token, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).await;
    assert_eq!(status, StatusCode::OK);
    let tools = json["result"]["tools"]
        .as_array()
        .unwrap_or_else(|| panic!("tools/list answers with a tools array: {json}"));
    tools
        .iter()
        .map(|tool| {
            tool["name"]
                .as_str()
                .unwrap_or_else(|| panic!("every listed tool has a name: {tool}"))
                .to_owned()
        })
        .collect()
}

pub async fn call_tool(app: &Application, token: &str, name: &str, arguments: Value) -> (StatusCode, Value) {
    rpc(
        app,
        token,
        json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }),
    )
    .await
}

pub fn structured(response: &Value) -> &Value {
    &response["result"]["structuredContent"]
}

pub async fn latest_entry(owner: &User) -> laravel::Result<AuditEntry> {
    let entry = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .order_by(AuditEntry::id.desc())
        .first()
        .await?;
    Ok(entry.expect("the attempt left an audit entry"))
}
