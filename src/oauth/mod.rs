mod params;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::db;
use laravel::model::{create, update};
use laravel::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::clients::{Callback, Client};
use crate::connections::{self, Approval, Issued};
use crate::events::{self, ConnectionsUpdated};
use crate::models::AuthorizationCode;
use params::Params;

const CODE_PREFIX: &str = "os_ac_";
const CODE_LENGTH: usize = 43;
const CODE_MINUTES: i64 = 5;
const CHALLENGE_LENGTH: usize = 43;
const VERIFIER_LENGTHS: std::ops::RangeInclusive<usize> = 43..=128;
const RESOURCE: &str = "resource";

#[derive(Clone, Debug)]
pub struct AuthorizationRequest {
    client: Client,
    redirect_uri: String,
    state: Option<String>,
    code_challenge: String,
}

pub enum Refusal {
    Local,
    Redirect(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenError {
    InvalidRequest,
    InvalidClient,
    InvalidGrant,
    InvalidTarget,
    UnsupportedGrantType,
}

pub fn issuer() -> String {
    laravel::config().app.url.trim_end_matches('/').to_owned()
}

pub fn resource() -> String {
    format!("{}/mcp", issuer())
}

pub fn resource_metadata_url() -> String {
    format!("{}/.well-known/oauth-protected-resource/mcp", issuer())
}

pub fn protected_resource_metadata() -> Value {
    json!({
        "resource": resource(),
        "authorization_servers": [issuer()],
        "bearer_methods_supported": ["header"],
    })
}

pub fn authorization_server_metadata() -> Value {
    let issuer = issuer();
    json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}/oauth/authorize"),
        "token_endpoint": format!("{issuer}/oauth/token"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
    })
}

impl AuthorizationRequest {
    pub fn parse(encoded: &str) -> Result<Self, Refusal> {
        let params = Params::parse(encoded);

        let client = params
            .single("client_id")
            .and_then(Client::from_id)
            .filter(|client| client.is_allowed())
            .ok_or(Refusal::Local)?;
        let redirect_uri = params
            .single("redirect_uri")
            .filter(|uri| client.callback(uri).is_some())
            .ok_or(Refusal::Local)?;
        let state = params.single("state").map(str::to_owned);
        let refuse = |error: &str| Refusal::Redirect(callback_url(redirect_uri, &state, [("error", error)]));

        if params.repeats_any_but(RESOURCE) {
            return Err(refuse("invalid_request"));
        }
        match params.single("response_type") {
            Some("code") => {}
            Some(_) => return Err(refuse("unsupported_response_type")),
            None => return Err(refuse("invalid_request")),
        }
        if params.single("code_challenge_method") != Some("S256") {
            return Err(refuse("invalid_request"));
        }
        let Some(code_challenge) = params
            .single("code_challenge")
            .filter(|challenge| is_challenge(challenge))
        else {
            return Err(refuse("invalid_request"));
        };
        if !names_this_resource(&params) {
            return Err(refuse("invalid_target"));
        }

        Ok(Self {
            client,
            redirect_uri: redirect_uri.to_owned(),
            state,
            code_challenge: code_challenge.to_owned(),
        })
    }

    pub const fn client(&self) -> Client {
        self.client
    }

    pub fn callback(&self) -> Callback<'_> {
        self.client
            .callback(&self.redirect_uri)
            .expect("a parsed request has a callback its client allows")
    }

    pub fn fields(&self) -> Vec<(&'static str, String)> {
        let mut fields = vec![
            ("response_type", "code".to_owned()),
            ("client_id", self.client.id().to_owned()),
            ("redirect_uri", self.redirect_uri.clone()),
            ("code_challenge", self.code_challenge.clone()),
            ("code_challenge_method", "S256".to_owned()),
            (RESOURCE, resource()),
        ];
        if let Some(state) = &self.state {
            fields.push(("state", state.clone()));
        }
        fields
    }

    pub fn query(&self) -> String {
        form_urlencoded::Serializer::new(String::new())
            .extend_pairs(self.fields())
            .finish()
    }

    pub async fn approve(&self, owner_id: i64, name: &str, lifetime_days: i16) -> laravel::Result<String> {
        let code = format!("{CODE_PREFIX}{}", laravel::str::random(CODE_LENGTH));

        create!(AuthorizationCode {
            user_id: owner_id,
            hash: connections::fingerprint(&code),
            client: self.client,
            redirect_uri: &self.redirect_uri,
            code_challenge: &self.code_challenge,
            connection_name: name,
            lifetime_days: lifetime_days,
            expires_at: laravel::now().plus(CODE_MINUTES.minutes()).timestamp(),
        })
        .await?;

        Ok(callback_url(&self.redirect_uri, &self.state, [("code", code.as_str())]))
    }

    pub fn deny(&self) -> String {
        callback_url(&self.redirect_uri, &self.state, [("error", "access_denied")])
    }
}

impl TokenError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::InvalidClient => "invalid_client",
            Self::InvalidGrant => "invalid_grant",
            Self::InvalidTarget => "invalid_target",
            Self::UnsupportedGrantType => "unsupported_grant_type",
        }
    }
}

pub async fn exchange(encoded: &str) -> laravel::Result<Result<Issued, TokenError>> {
    let params = Params::parse(encoded);

    let Some(client) = params
        .single("client_id")
        .and_then(Client::from_id)
        .filter(|client| client.is_allowed())
    else {
        return Ok(Err(TokenError::InvalidClient));
    };
    if params.repeats_any_but(RESOURCE) {
        return Ok(Err(TokenError::InvalidRequest));
    }
    match params.single("grant_type") {
        Some("authorization_code") => {}
        Some(_) => return Ok(Err(TokenError::UnsupportedGrantType)),
        None => return Ok(Err(TokenError::InvalidRequest)),
    }
    let (Some(code), Some(verifier), Some(redirect_uri)) = (
        params.single("code"),
        params.single("code_verifier").filter(|verifier| is_verifier(verifier)),
        params.single("redirect_uri"),
    ) else {
        return Ok(Err(TokenError::InvalidRequest));
    };
    if !names_this_resource(&params) {
        return Ok(Err(TokenError::InvalidTarget));
    }

    let now = laravel::now().timestamp();
    let Some(found) = AuthorizationCode::query()
        .use_write_connection()
        .filter(AuthorizationCode::hash.eq(connections::fingerprint(code)))
        .first()
        .await?
    else {
        return Ok(Err(TokenError::InvalidGrant));
    };
    if found.client != client || found.redirect_uri != redirect_uri || found.code_challenge != challenge_of(verifier) {
        return Ok(Err(TokenError::InvalidGrant));
    }
    if found.connection_id.is_some() {
        return refuse_replay(&found).await;
    }
    if found.expires_at <= now {
        return Ok(Err(TokenError::InvalidGrant));
    }

    let redeemed = db::transaction(async |_| {
        let issued = connections::connect(
            found.user_id,
            Approval {
                client: found.client,
                name: found.connection_name.clone(),
                lifetime_days: found.lifetime_days,
            },
        )
        .await?;

        let unredeemed = AuthorizationCode::query()
            .filter(AuthorizationCode::id.eq(found.id) & AuthorizationCode::redeemed_at.is_null());
        let claimed = update!(unredeemed {
            redeemed_at: now,
            connection_id: issued.connection_id,
        })
        .await?;
        if claimed == 1 {
            return Ok(Ok(issued));
        }

        connections::discard(issued).await?;
        refuse_replay(&found).await
    })
    .await;

    if matches!(redeemed, Ok(Ok(_))) {
        events::publish(ConnectionsUpdated { user_id: found.user_id }).await;
    }

    match redeemed {
        Err(error) if db::is_foreign_key_violation(&error) => Ok(Err(TokenError::InvalidGrant)),
        outcome => outcome,
    }
}

async fn refuse_replay(code: &AuthorizationCode) -> laravel::Result<Result<Issued, TokenError>> {
    let redeemed = AuthorizationCode::query()
        .use_write_connection()
        .filter(AuthorizationCode::id.eq(code.id))
        .value(AuthorizationCode::connection_id)
        .await?
        .flatten();
    if let Some(connection_id) = redeemed {
        connections::revoke(code.user_id, connection_id).await?;
    }

    Ok(Err(TokenError::InvalidGrant))
}

fn callback_url<'a>(
    redirect_uri: &str,
    state: &Option<String>,
    outcome: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> String {
    let mut query = form_urlencoded::Serializer::new(String::new());
    query.extend_pairs(outcome);
    if let Some(state) = state {
        query.append_pair("state", state);
    }
    query.append_pair("iss", &issuer());

    format!("{redirect_uri}?{}", query.finish())
}

fn names_this_resource(params: &Params) -> bool {
    let resource = resource();
    let mut named = params.all(RESOURCE).peekable();

    named.peek().is_some() && named.all(|value| value == resource)
}

fn is_challenge(challenge: &str) -> bool {
    challenge.len() == CHALLENGE_LENGTH
        && challenge
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn is_verifier(verifier: &str) -> bool {
    VERIFIER_LENGTHS.contains(&verifier.len())
        && verifier
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~'))
}

fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier))
}
