use laravel::db::{self, col, values};
use laravel::http::{Json, Next, Request, Response, StatusCode, middleware};
use laravel::prelude::*;
use laravel::time::Timestamp;
use ring::rand::{SecureRandom, SystemRandom};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::agents::{self, Refusal};
use crate::gate::Admission;
use crate::modules::ModuleKey;
use crate::oauth;
use crate::spaces::SpaceId;

pub const TICKET_TTL_MINUTES: i64 = 10;
const TOKEN_BYTES: usize = 32;
const TOKEN_HEX_LEN: usize = TOKEN_BYTES * 2;

#[derive(Clone, Debug)]
pub struct IssuedLink {
    pub url: String,
    pub expires_at: Timestamp,
}

#[derive(Clone, Debug, db::FromRow)]
pub struct RedeemedTicket {
    pub token_hash: String,
    pub user_id: i64,
    pub connection_id: i64,
    pub module_key: String,
    pub tool_name: String,
    pub space_id: i64,
    pub payload_json: String,
    pub expires_at: Timestamp,
}

impl RedeemedTicket {
    pub fn payload<T: DeserializeOwned>(&self) -> Option<T> {
        serde_json::from_str(&self.payload_json).ok()
    }
}

pub async fn issue(
    admission: &Admission,
    module_key: ModuleKey,
    tool_name: &'static str,
    space_id: SpaceId,
    subpath: &str,
    payload: &impl Serialize,
) -> laravel::Result<IssuedLink> {
    let raw_token = random_hex_token()?;
    let token_hash = agents::fingerprint(&raw_token);
    let now = laravel::now();
    let created_at = now.timestamp();
    let expires_at = now.plus(TICKET_TTL_MINUTES.minutes()).timestamp();
    let payload_json = serde_json::to_string(payload).map_err(|error| laravel::Error::msg(error.to_string()))?;

    db::table("transfer_tickets")
        .insert(values! {
            token_hash: token_hash.as_str(),
            user_id: admission.user_id,
            connection_id: admission.connection_id,
            module_key: module_key.as_str(),
            tool_name: tool_name,
            space_id: space_id.get(),
            payload_json: payload_json.as_str(),
            expires_at: expires_at,
            created_at: created_at,
        })
        .await?;

    let base = oauth::issuer();
    let url = format!(
        "{}/transfers/{}/{}/{}",
        base.trim_end_matches('/'),
        module_key.as_str(),
        subpath.trim_matches('/'),
        raw_token
    );

    Ok(IssuedLink { url, expires_at })
}

#[middleware]
pub(crate) async fn redeem(mut request: Request, next: Next, module: ModuleKey) -> Response {
    let Some(raw_token) = extract_token(request.path()) else {
        return json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer link is not valid. Request a new link from OS.",
        );
    };
    let token_hash = agents::fingerprint(raw_token);
    let ticket: Option<RedeemedTicket> = match db::table("transfer_tickets")
        .use_write_connection()
        .filter(col("token_hash").eq(token_hash.as_str()) & col("module_key").eq(module.as_str()))
        .select([
            "token_hash",
            "user_id",
            "connection_id",
            "module_key",
            "tool_name",
            "space_id",
            "payload_json",
            "expires_at",
        ])
        .first()
        .await
    {
        Ok(ticket) => ticket,
        Err(error) => {
            tracing::error!(%error, module = module.as_str(), "OS could not look up a transfer ticket");
            return json_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "OS could not verify this transfer link right now. Try again.",
            );
        }
    };

    let Some(ticket) = ticket else {
        return json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer link is not valid. Request a new link from OS.",
        );
    };

    if ticket.expires_at <= laravel::now().timestamp() {
        return json_error(
            StatusCode::FORBIDDEN,
            "ticket_expired",
            "This transfer link expired. Request a new link from OS.",
        );
    }

    match agents::resume(ticket.user_id, ticket.connection_id).await {
        Ok(agent) => {
            request.extensions_mut().insert(agent);
            request.extensions_mut().insert(ticket);
            next.run(request).await
        }
        Err(Refusal::Missing | Refusal::Invalid) => json_error(
            StatusCode::UNAUTHORIZED,
            "connection_revoked",
            "This connection is no longer active on OS.",
        ),
        Err(Refusal::Unavailable(error)) => {
            tracing::error!(%error, "OS could not check an agent's connection for a transfer");
            json_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "OS could not check this connection right now. Try again.",
            )
        }
    }
}

pub fn json_error(status: StatusCode, reason: &str, message: &str) -> Response {
    (
        status,
        Json(json!({
            "outcome": "refused",
            "reason": reason,
            "message": message,
        })),
    )
        .into_response()
        .with_header("cache-control", "no-store")
}

fn extract_token(path: &str) -> Option<&str> {
    let token = path.rsplit('/').next()?;
    let valid = token.len() == TOKEN_HEX_LEN && token.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    valid.then_some(token)
}

fn random_hex_token() -> laravel::Result<String> {
    let mut bytes = [0_u8; TOKEN_BYTES];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| laravel::Error::msg("OS could not generate random bytes for a transfer ticket"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}
