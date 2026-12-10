use laravel::db::{self, col, values};
use laravel::http::{Json, Next, Request, Response, StatusCode, header, middleware};
use laravel::prelude::*;
use laravel::time::Timestamp;
use ring::rand::{SecureRandom, SystemRandom};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::capabilities;
use crate::connections::{self, AuthenticatedConnection, Refusal};
use crate::gate::{
    self, Admission, Attempt, Claims, EntryId, Finished, Gated, Refusal as GateRefusal, Signature, Target,
};
use crate::modules::ModuleKey;
use crate::oauth;
use crate::spaces::SpaceId;

pub const TICKET_TTL_MINUTES: i64 = 10;
const TOKEN_BYTES: usize = 32;
const TOKEN_HEX_LEN: usize = TOKEN_BYTES * 2;

#[derive(Clone, Debug)]
pub struct IssuedTransfer {
    pub url: String,
    pub token: String,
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
) -> laravel::Result<IssuedTransfer> {
    let raw_token = random_hex_token()?;
    let token_hash = connections::fingerprint(&raw_token);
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
        "{}/transfers/{}/{}",
        base.trim_end_matches('/'),
        module_key.as_str(),
        subpath.trim_matches('/')
    );

    Ok(IssuedTransfer {
        url,
        token: raw_token,
        expires_at,
    })
}

#[derive(Clone, Copy)]
pub(crate) struct AuditedTransfer;

#[middleware]
pub(crate) async fn redeem(mut request: Request, next: Next, module: ModuleKey) -> Response {
    let Some(raw_token) = request.bearer_token().and_then(valid_token).map(str::to_owned) else {
        return json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer ticket is missing or not valid. Request a new transfer from OS.",
        );
    };
    request.headers_mut().remove(header::AUTHORIZATION);
    match verify_ticket(&raw_token, module.as_str()).await {
        Ok((caller, ticket)) => {
            request.extensions_mut().insert(caller);
            request.extensions_mut().insert(ticket);
            next.run(request).await
        }
        Err(response) => response,
    }
}

#[middleware]
pub(crate) async fn audit_rejected_payloads(request: Request, next: Next) -> Response {
    let Some(module_segment) = request
        .path()
        .strip_prefix("/transfers/")
        .and_then(|rest| rest.split('/').next())
        .filter(|segment| !segment.is_empty())
        .map(str::to_owned)
    else {
        return next.run(request).await;
    };
    let raw_token = request.bearer_token().and_then(valid_token).map(str::to_owned);

    let response = next.run(request).await;
    if response.status() != StatusCode::PAYLOAD_TOO_LARGE || response.extensions().get::<AuditedTransfer>().is_some() {
        return response;
    }

    let Some(raw_token) = raw_token else {
        return json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer ticket is missing or not valid. Request a new transfer from OS.",
        );
    };

    let (caller, ticket) = match verify_ticket(&raw_token, &module_segment).await {
        Ok(verified) => verified,
        Err(refusal) => return refusal,
    };

    if ticket.space_id <= 0 {
        return json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer link is not valid.",
        );
    }

    let Ok(catalog) = capabilities::catalog().await else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "OS could not check permissions right now. Try again.",
        );
    };
    let Some(tool) = catalog.tool(&ticket.tool_name).copied() else {
        return response;
    };

    let gated = match gate::run(
        &caller,
        &tool,
        Target::Space(SpaceId::new(ticket.space_id)),
        Signature::Absent,
        Claims::default(),
        RejectedPayload,
    )
    .await
    {
        Ok(gated) => gated,
        Err(_) => {
            return json_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "OS could not check this connection's permission right now. Try again.",
            );
        }
    };

    match gated {
        Gated::Refused(refusal) => refusal_response(refusal),
        Gated::UnknownAgent { .. } => unknown_agent_response(),
        Gated::InvalidInput | Gated::Finished(_) => (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({
                "outcome": "not_attached",
                "reason": "invalid_input",
                "message": "This file is larger than the configured maximum.",
            })),
        )
            .into_response()
            .with_header("cache-control", "no-store"),
    }
}

struct RejectedPayload;

impl Attempt for RejectedPayload {
    type Output = ();

    fn is_valid(&self) -> bool {
        false
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, _admission: Admission) -> Finished<Self::Output> {
        Finished::Failed(gate::Failure::InvalidInput)
    }
}

async fn verify_ticket(
    raw_token: &str,
    module_key: &str,
) -> Result<(AuthenticatedConnection, RedeemedTicket), Response> {
    let token_hash = connections::fingerprint(raw_token);
    let ticket: Option<RedeemedTicket> = match db::table("transfer_tickets")
        .use_write_connection()
        .filter(col("token_hash").eq(token_hash.as_str()) & col("module_key").eq(module_key))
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
            tracing::error!(%error, module = module_key, "OS could not look up a transfer ticket");
            return Err(json_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "OS could not verify this transfer link right now. Try again.",
            ));
        }
    };

    let Some(ticket) = ticket else {
        return Err(json_error(
            StatusCode::FORBIDDEN,
            "ticket_invalid",
            "This transfer link is not valid. Request a new link from OS.",
        ));
    };

    if ticket.expires_at <= laravel::now().timestamp() {
        return Err(json_error(
            StatusCode::FORBIDDEN,
            "ticket_expired",
            "This transfer link expired. Request a new link from OS.",
        ));
    }

    match connections::resume(ticket.user_id, ticket.connection_id).await {
        Ok(caller) => Ok((caller, ticket)),
        Err(Refusal::Missing | Refusal::Invalid) => Err(json_error(
            StatusCode::UNAUTHORIZED,
            "connection_revoked",
            "This connection is no longer active on OS.",
        )),
        Err(Refusal::Unavailable(error)) => {
            tracing::error!(%error, "OS could not check an agent's connection for a transfer");
            Err(json_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "OS could not check this connection right now. Try again.",
            ))
        }
    }
}

pub fn refusal_response(refusal: GateRefusal) -> Response {
    match refusal {
        GateRefusal::ModuleOff => json_error(
            StatusCode::CONFLICT,
            "module_off",
            "This module is turned off on OS right now.",
        ),
        GateRefusal::ConnectionRevoked => json_error(
            StatusCode::UNAUTHORIZED,
            "connection_revoked",
            "This connection is no longer active on OS.",
        ),
        GateRefusal::ConnectionExpired => json_error(
            StatusCode::UNAUTHORIZED,
            "connection_expired",
            "This connection has expired on OS.",
        ),
        GateRefusal::ClientBlocked => json_error(
            StatusCode::UNAUTHORIZED,
            "client_blocked",
            "This client is blocked on OS.",
        ),
        GateRefusal::NotGranted | GateRefusal::DeniedByGrant => json_error(
            StatusCode::FORBIDDEN,
            "not_granted",
            "This connection isn't allowed to perform this action in that Space.",
        ),
        GateRefusal::ApprovalUnavailable => json_error(
            StatusCode::FORBIDDEN,
            "approval_unavailable",
            "OS refused this transfer.",
        ),
    }
}

pub fn unknown_agent_response() -> Response {
    json_error(StatusCode::FORBIDDEN, "unknown_agent", "OS refused this transfer.")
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

fn valid_token(token: &str) -> Option<&str> {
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
