use std::future::Future;
use std::time::Duration;

use laravel::db;
use laravel::model::{create, update};
use serde::Serialize;

use crate::agents::Agent;
use crate::capabilities::Capability;
use crate::grants;
use crate::models::{AuditEntry, Connection, GrantMode, Liveness, Outcome, Reason};
use crate::modules::{self, Switch};

const ACTION_BUDGET: Duration = Duration::from_secs(30);
pub const PURPOSE_MAX_CHARS: usize = 200;
pub const SESSION_MAX_CHARS: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct EntryId(pub i64);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Claims {
    purpose: Option<String>,
    session: Option<String>,
}

impl Claims {
    pub fn from_client(purpose: Option<&str>, session: Option<&str>) -> Self {
        Self {
            purpose: purpose.and_then(|value| sanitize_claim(value, PURPOSE_MAX_CHARS)),
            session: session.and_then(|value| sanitize_claim(value, SESSION_MAX_CHARS)),
        }
    }

    pub fn purpose(&self) -> Option<&str> {
        self.purpose.as_deref()
    }

    pub fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }
}

#[derive(Clone, Debug)]
pub struct Admission {
    pub entry: EntryId,
    pub user_id: i64,
    pub connection_name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    ConnectionRevoked,
    ConnectionExpired,
    ClientBlocked,
    NotGranted,
    DeniedByGrant,
    ModuleOff,
    ApprovalUnavailable,
}

impl Refusal {
    pub const fn reason(self) -> Reason {
        match self {
            Self::ConnectionRevoked => Reason::ConnectionRevoked,
            Self::ConnectionExpired => Reason::ConnectionExpired,
            Self::ClientBlocked => Reason::ClientBlocked,
            Self::NotGranted => Reason::NotGranted,
            Self::DeniedByGrant => Reason::DeniedByGrant,
            Self::ModuleOff => Reason::ModuleOff,
            Self::ApprovalUnavailable => Reason::ApprovalUnavailable,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Core,
    Module(Switch),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    InvalidInput,
    NotConfigured,
    NoRecipients,
    Unreachable,
    TimedOut,
    Internal,
}

impl Failure {
    pub const fn reason(self) -> Reason {
        match self {
            Self::InvalidInput => Reason::InvalidInput,
            Self::NotConfigured => Reason::NotConfigured,
            Self::NoRecipients => Reason::NoRecipients,
            Self::Unreachable => Reason::Unreachable,
            Self::TimedOut => Reason::TimedOut,
            Self::Internal => Reason::Internal,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finished<T> {
    Succeeded(T),
    Failed(Failure),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gated<T> {
    Refused(Refusal),
    InvalidInput,
    Finished(Finished<T>),
}

#[derive(Debug, thiserror::Error)]
#[error("OS could not check or record this attempt.")]
pub struct Unavailable;

pub trait Attempt: Send + 'static {
    type Output: Send + 'static;

    fn is_valid(&self) -> bool;

    fn record(&self, entry: EntryId, user_id: i64) -> impl Future<Output = laravel::Result<()>> + Send;

    fn perform(self, admission: Admission) -> impl Future<Output = Finished<Self::Output>> + Send;
}

pub async fn visible(agent: &Agent) -> Result<Vec<Capability>, Unavailable> {
    grants::visible(agent.user_id(), agent.connection_id())
        .await
        .map_err(|error| {
            tracing::error!(%error, connection_id = agent.connection_id(), "OS could not read connection grants");
            Unavailable
        })
}

pub async fn run<A: Attempt>(
    agent: &Agent,
    capability: &Capability,
    claims: Claims,
    attempt: A,
) -> Result<Gated<A::Output>, Unavailable> {
    let user_id = agent.user_id();
    let connection_id = agent.connection_id();
    let key = capability.key();
    let owner = capability.owner();
    let valid_input = attempt.is_valid();

    enum Stage {
        Refused(Refusal),
        InvalidInput,
        Admitted(Admission),
    }

    let stage = db::transaction_with_attempts(3, async |_| {
        let Some(connection) = Connection::query()
            .filter(Connection::id.eq(connection_id) & Connection::user_id.eq(user_id))
            .shared_lock()
            .first()
            .await?
        else {
            return Err(laravel::Error::msg("Connection no longer exists."));
        };

        let now = laravel::now().timestamp();
        let mode = grants::mode_locked(user_id, connection_id, key).await?;
        let availability = modules::availability_locked(owner).await?;

        if let Some(refusal) = decide(connection.liveness(now), mode, availability) {
            let entry = create!(AuditEntry {
                user_id: user_id,
                connection_id: connection_id,
                capability: Some(key.as_str().to_owned()),
                outcome: Some(Outcome::Refused),
                reason: Some(refusal.reason()),
                claimed_purpose: claims.purpose.clone(),
                claimed_session: claims.session.clone(),
                started_at: now,
                finished_at: Some(now),
            })
            .await?;

            if valid_input {
                attempt.record(EntryId(entry.id), user_id).await?;
            }

            return Ok(Stage::Refused(refusal));
        }

        if !valid_input {
            create!(AuditEntry {
                user_id: user_id,
                connection_id: connection_id,
                capability: Some(key.as_str().to_owned()),
                outcome: Some(Outcome::Failed),
                reason: Some(Reason::InvalidInput),
                claimed_purpose: claims.purpose.clone(),
                claimed_session: claims.session.clone(),
                started_at: now,
                finished_at: Some(now),
            })
            .await?;

            return Ok(Stage::InvalidInput);
        }

        let entry = create!(AuditEntry {
            user_id: user_id,
            connection_id: connection_id,
            capability: Some(key.as_str().to_owned()),
            outcome: None,
            reason: None,
            claimed_purpose: claims.purpose.clone(),
            claimed_session: claims.session.clone(),
            started_at: now,
            finished_at: None,
        })
        .await?;

        attempt.record(EntryId(entry.id), user_id).await?;

        Ok(Stage::Admitted(Admission {
            entry: EntryId(entry.id),
            user_id,
            connection_name: connection.name,
        }))
    })
    .await
    .map_err(|error| {
        tracing::error!(%error, connection_id, "OS could not check permission or record attempt");
        Unavailable
    })?;

    let admission = match stage {
        Stage::Refused(refusal) => return Ok(Gated::Refused(refusal)),
        Stage::InvalidInput => return Ok(Gated::InvalidInput),
        Stage::Admitted(admission) => admission,
    };

    let entry = admission.entry;
    let handle = laravel::task::spawn(async move {
        let finished = match tokio::time::timeout(ACTION_BUDGET, attempt.perform(admission)).await {
            Ok(finished) => finished,
            Err(_) => Finished::Failed(Failure::TimedOut),
        };

        let (outcome, reason) = match &finished {
            Finished::Succeeded(_) => (Outcome::Succeeded, None),
            Finished::Failed(failure) => (Outcome::Failed, Some(failure.reason())),
        };
        record_outcome(entry, user_id, outcome, reason).await;

        finished
    });

    match handle.await {
        Ok(finished) => Ok(Gated::Finished(finished)),
        Err(_) => {
            record_outcome(entry, user_id, Outcome::Failed, Some(Reason::Internal)).await;
            Ok(Gated::Finished(Finished::Failed(Failure::Internal)))
        }
    }
}

pub(crate) async fn refuse_connection(user_id: i64, connection_id: i64, liveness: Liveness) -> laravel::Result<()> {
    let Some(reason) = refusal_for_liveness(liveness) else {
        return Ok(());
    };
    let now = laravel::now().timestamp();

    create!(AuditEntry {
        user_id: user_id,
        connection_id: connection_id,
        capability: None,
        outcome: Some(Outcome::Refused),
        reason: Some(reason),
        claimed_purpose: None,
        claimed_session: None,
        started_at: now,
        finished_at: Some(now),
    })
    .await?;

    Ok(())
}

pub fn decide(liveness: Liveness, mode: Option<GrantMode>, availability: Availability) -> Option<Refusal> {
    match liveness {
        Liveness::Revoked => Some(Refusal::ConnectionRevoked),
        Liveness::Ended => Some(Refusal::ConnectionExpired),
        Liveness::Blocked => Some(Refusal::ClientBlocked),
        Liveness::Active => match (mode, availability) {
            (None, _) => Some(Refusal::NotGranted),
            (Some(GrantMode::Deny), _) => Some(Refusal::DeniedByGrant),
            (Some(_), Availability::Module(Switch::Off)) => Some(Refusal::ModuleOff),
            (Some(GrantMode::Ask), _) => Some(Refusal::ApprovalUnavailable),
            (Some(GrantMode::Allow), _) => None,
        },
    }
}

const fn refusal_for_liveness(liveness: Liveness) -> Option<Reason> {
    match liveness {
        Liveness::Revoked => Some(Reason::ConnectionRevoked),
        Liveness::Ended => Some(Reason::ConnectionExpired),
        Liveness::Blocked => Some(Reason::ClientBlocked),
        Liveness::Active => None,
    }
}

async fn record_outcome(entry: EntryId, user_id: i64, outcome: Outcome, reason: Option<Reason>) {
    let finished_at = laravel::now().timestamp();
    let result = update!(AuditEntry::query().filter(
        AuditEntry::id.eq(entry.0) & AuditEntry::user_id.eq(user_id) & AuditEntry::outcome.is_null()
    ) {
        outcome: Some(outcome),
        reason: reason,
        finished_at: Some(finished_at),
    })
    .await;

    if result.is_err() {
        tracing::error!(entry_id = entry.0, "OS could not record the outcome of an attempt");
    }
}

pub(crate) fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

fn sanitize_claim(raw: &str, max_chars: usize) -> Option<String> {
    let mut cleaned = String::new();
    let mut last_was_space = true;

    for ch in raw.chars() {
        if is_bidi_control(ch) {
            continue;
        }
        if ch.is_whitespace() {
            if !last_was_space {
                cleaned.push(' ');
                last_was_space = true;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        cleaned.push(ch);
        last_was_space = false;
    }

    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }

    let truncated: String = trimmed.chars().take(max_chars).collect();
    let truncated = truncated.trim_end();
    (!truncated.is_empty()).then(|| truncated.to_owned())
}
