use std::future::Future;
use std::time::Duration;

use laravel::db;
use laravel::model::{create, update};
use laravel::time::Timestamp;
use rmcp::model::JsonObject;
use serde::Serialize;
use serde_json::Value;

use crate::agents::{self, AgentRef};
use crate::capabilities::{
    self, AGENT_ARGUMENT, Capability, CapabilityKey, Naming, Owner, Reach, SPACE_ARGUMENT, Scope, Tool,
};
use crate::connections::AuthenticatedConnection;
use crate::events::{self, InboxUpdated};
use crate::grants::{self, GrantScope, SpaceGrant};
use crate::inbox;
use crate::models::{AuditEntry, Connection, GrantMode, Liveness, Outcome, Reason, Space};
use crate::modules::{self, Switch};
use crate::names::NAME_MAX_CHARS;
use crate::spaces::SpaceId;

pub const ACTION_BUDGET: Duration = Duration::from_secs(30);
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signature {
    Absent,
    Claimed(String),
    Malformed,
}

impl Signature {
    pub fn of(arguments: &mut JsonObject) -> Self {
        match arguments.remove(AGENT_ARGUMENT) {
            None => Self::Absent,
            Some(Value::String(claimed)) => Self::Claimed(claimed),
            Some(_) => Self::Malformed,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Installation,
    Space(SpaceId),
    UnverifiedSpace,
    EverySpace,
    Discovery,
}

impl Target {
    pub fn of(reach: Reach, arguments: &mut JsonObject) -> Self {
        let Reach::Space(naming) = reach else {
            return match reach {
                Reach::Discovery => Self::Discovery,
                Reach::Installation | Reach::Space(_) => Self::Installation,
            };
        };

        match (arguments.remove(SPACE_ARGUMENT), naming) {
            (None, Naming::Optional) => Self::EverySpace,
            (None, Naming::Required) => Self::UnverifiedSpace,
            (Some(value), _) => value
                .as_i64()
                .filter(|id| *id > 0)
                .map_or(Self::UnverifiedSpace, |id| Self::Space(SpaceId::new(id))),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrantedSpace {
    pub id: SpaceId,
    pub name: String,
    pub capabilities: Vec<CapabilityKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdmittedTarget {
    Installation,
    One(GrantedSpace),
    EveryAllowed(Vec<GrantedSpace>),
    Discovery(Vec<GrantedSpace>),
}

#[derive(Clone, Debug)]
pub struct Admission {
    pub entry: Option<EntryId>,
    pub user_id: i64,
    pub connection_id: i64,
    pub connection_name: String,
    target: AdmittedTarget,
    agent: Option<AgentRef>,
}

impl Admission {
    pub const fn agent(&self) -> Option<&AgentRef> {
        self.agent.as_ref()
    }

    pub const fn target(&self) -> &AdmittedTarget {
        &self.target
    }

    pub fn space(&self) -> Option<&GrantedSpace> {
        match &self.target {
            AdmittedTarget::One(only) => Some(only),
            AdmittedTarget::Installation | AdmittedTarget::EveryAllowed(_) | AdmittedTarget::Discovery(_) => None,
        }
    }

    pub fn space_ids(&self) -> Vec<i64> {
        self.spaces().iter().map(|space| space.id.get()).collect()
    }

    pub fn spaces(&self) -> &[GrantedSpace] {
        match &self.target {
            AdmittedTarget::Installation => &[],
            AdmittedTarget::One(only) => std::slice::from_ref(only),
            AdmittedTarget::EveryAllowed(spaces) | AdmittedTarget::Discovery(spaces) => spaces.as_slice(),
        }
    }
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
    NotFound,
    VersionConflict,
    AlreadyExists,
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
            Self::NotFound => Reason::NotFound,
            Self::VersionConflict => Reason::VersionConflict,
            Self::AlreadyExists => Reason::AlreadyExists,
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
    UnknownAgent { valid_names: Vec<String> },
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

    fn declined(_output: &Self::Output) -> Option<Failure> {
        None
    }
}

pub async fn visible(caller: &AuthenticatedConnection) -> Result<Vec<Tool>, Unavailable> {
    grants::visible(caller.user_id(), caller.connection_id())
        .await
        .map_err(|error| {
            tracing::error!(%error, connection_id = caller.connection_id(), "OS could not read connection grants");
            Unavailable
        })
}

pub async fn run<A: Attempt>(
    caller: &AuthenticatedConnection,
    tool: &Tool,
    target: Target,
    signature: Signature,
    claims: Claims,
    attempt: A,
) -> Result<Gated<A::Output>, Unavailable> {
    let user_id = caller.user_id();
    let connection_id = caller.connection_id();
    let key = tool.capability();
    let tool_name = tool.name();
    let valid_input = attempt.is_valid();

    enum Stage {
        Refused(Refusal),
        UnknownAgent(Vec<String>),
        InvalidInput,
        Admitted(Admission, Trail),
    }

    let stage = db::transaction_with_attempts(3, async |_| {
        crate::config::database::reserve_sqlite_writer().await?;
        let position = inbox::next_position(user_id).await?;
        let Some(connection) = Connection::query()
            .filter(Connection::id.eq(connection_id) & Connection::user_id.eq(user_id))
            .shared_lock()
            .first()
            .await?
        else {
            return Err(laravel::Error::msg("Connection no longer exists."));
        };

        let now = laravel::now().timestamp();
        let standing = standing_locked(user_id, connection_id, tool, target).await?;
        let mut opening = Opening {
            user_id,
            connection_id,
            capability: key.as_str(),
            tool: tool_name,
            claims: claims.clone(),
            started_at: now,
            space_id: standing.recorded.as_ref().map(|space| space.id.get()),
            space_name: standing.recorded.as_ref().map(|space| space.name.clone()),
            claimed_agent_id: None,
            claimed_agent_name: None,
        };

        if let Some(refusal) = decide(connection.liveness(now), standing.mode, standing.availability) {
            let entry = opening
                .insert(position, Some(Outcome::Refused), Some(refusal.reason()), Some(now))
                .await?;

            if valid_input {
                attempt.record(EntryId(entry.id), user_id).await?;
            }

            return Ok(Stage::Refused(refusal));
        }

        let signer = match &signature {
            Signature::Absent => None,
            Signature::Malformed => {
                opening
                    .insert(position, Some(Outcome::Failed), Some(Reason::InvalidInput), Some(now))
                    .await?;

                return Ok(Stage::InvalidInput);
            }
            Signature::Claimed(claimed) => {
                opening.claimed_agent_name = sanitize_claim(claimed, NAME_MAX_CHARS);
                let Some(agent) = agents::resolve_locked(user_id, claimed).await? else {
                    let entry = opening
                        .insert(position, Some(Outcome::Refused), Some(Reason::UnknownAgent), Some(now))
                        .await?;
                    if valid_input {
                        attempt.record(EntryId(entry.id), user_id).await?;
                    }

                    return Ok(Stage::UnknownAgent(agents::live_names(user_id).await?));
                };
                opening.claimed_agent_id = Some(agent.id);
                Some(agent)
            }
        };

        if !valid_input {
            opening
                .insert(position, Some(Outcome::Failed), Some(Reason::InvalidInput), Some(now))
                .await?;

            return Ok(Stage::InvalidInput);
        }

        let (entry, trail) = if tool.is_quiet() {
            (None, Trail::Quiet(Box::new(opening)))
        } else {
            let entry = EntryId(opening.insert(position, None, None, None).await?.id);
            attempt.record(entry, user_id).await?;
            (Some(entry), Trail::Open { entry, user_id })
        };

        Ok(Stage::Admitted(
            Admission {
                entry,
                user_id,
                connection_id,
                connection_name: connection.name,
                target: standing.admitted,
                agent: signer,
            },
            trail,
        ))
    })
    .await
    .map_err(|error| {
        tracing::error!(%error, connection_id, "OS could not check permission or record attempt");
        Unavailable
    })?;

    let (admission, trail) = match stage {
        Stage::Admitted(admission, trail) => (admission, trail),
        Stage::Refused(refusal) => {
            events::publish(InboxUpdated { user_id }).await;
            return Ok(Gated::Refused(refusal));
        }
        Stage::UnknownAgent(valid_names) => {
            events::publish(InboxUpdated { user_id }).await;
            return Ok(Gated::UnknownAgent { valid_names });
        }
        Stage::InvalidInput => {
            events::publish(InboxUpdated { user_id }).await;
            return Ok(Gated::InvalidInput);
        }
    };
    if let Trail::Open { .. } = trail {
        events::publish(InboxUpdated { user_id }).await;
    }

    let handle = laravel::task::spawn(async move {
        let action =
            laravel::task::spawn(async move { tokio::time::timeout(ACTION_BUDGET, attempt.perform(admission)).await });
        let finished = match action.await {
            Ok(Ok(finished)) => finished,
            Ok(Err(_)) => Finished::Failed(Failure::TimedOut),
            Err(_) => Finished::Failed(Failure::Internal),
        };

        let (outcome, reason) = match &finished {
            Finished::Succeeded(output) => match A::declined(output) {
                Some(failure) => (Outcome::Failed, Some(failure.reason())),
                None => (Outcome::Succeeded, None),
            },
            Finished::Failed(failure) => (Outcome::Failed, Some(failure.reason())),
        };
        trail.finish(outcome, reason).await;

        finished
    });

    Ok(Gated::Finished(
        handle.await.unwrap_or(Finished::Failed(Failure::Internal)),
    ))
}

struct Opening {
    user_id: i64,
    connection_id: i64,
    capability: &'static str,
    tool: &'static str,
    claims: Claims,
    started_at: Timestamp,
    space_id: Option<i64>,
    space_name: Option<String>,
    claimed_agent_id: Option<i64>,
    claimed_agent_name: Option<String>,
}

impl Opening {
    async fn insert(
        &self,
        position: i64,
        outcome: Option<Outcome>,
        reason: Option<Reason>,
        finished_at: Option<Timestamp>,
    ) -> laravel::Result<AuditEntry> {
        create!(AuditEntry {
            user_id: self.user_id,
            connection_id: self.connection_id,
            capability: Some(self.capability.to_owned()),
            tool: Some(self.tool.to_owned()),
            outcome: outcome,
            reason: reason,
            claimed_purpose: self.claims.purpose.clone(),
            claimed_session: self.claims.session.clone(),
            started_at: self.started_at,
            finished_at: finished_at,
            space_id: self.space_id,
            space_name: self.space_name.clone(),
            claimed_agent_id: self.claimed_agent_id,
            claimed_agent_name: self.claimed_agent_name.clone(),
            inbox_position: position,
        })
        .await
    }

    async fn record_unsuccessful(self, outcome: Outcome, reason: Option<Reason>) {
        let user_id = self.user_id;
        let recorded = db::transaction(async |_| {
            crate::config::database::reserve_sqlite_writer().await?;
            let position = inbox::next_position(user_id).await?;
            self.insert(position, Some(outcome), reason, Some(laravel::now().timestamp()))
                .await
        })
        .await;

        if recorded.is_err() {
            tracing::error!(tool = self.tool, "OS could not record an unsuccessful quiet attempt");
            return;
        }
        events::publish(InboxUpdated { user_id }).await;
    }
}

enum Trail {
    Open { entry: EntryId, user_id: i64 },
    Quiet(Box<Opening>),
}

impl Trail {
    async fn finish(self, outcome: Outcome, reason: Option<Reason>) {
        match self {
            Self::Open { entry, user_id } => record_outcome(entry, user_id, outcome, reason).await,
            Self::Quiet(_) if outcome == Outcome::Succeeded => {}
            Self::Quiet(opening) => opening.record_unsuccessful(outcome, reason).await,
        }
    }
}

pub(crate) async fn refuse_connection(user_id: i64, connection_id: i64, liveness: Liveness) -> laravel::Result<()> {
    let Some(reason) = refusal_for_liveness(liveness) else {
        return Ok(());
    };
    db::transaction(async |_| {
        crate::config::database::reserve_sqlite_writer().await?;
        let position = inbox::next_position(user_id).await?;
        let now = laravel::now().timestamp();

        create!(AuditEntry {
            user_id: user_id,
            connection_id: connection_id,
            capability: None,
            tool: None,
            outcome: Some(Outcome::Refused),
            reason: Some(reason),
            claimed_purpose: None,
            claimed_session: None,
            started_at: now,
            finished_at: Some(now),
            space_id: None,
            space_name: None,
            inbox_position: position,
        })
        .await
    })
    .await?;
    events::publish(InboxUpdated { user_id }).await;

    Ok(())
}

struct Standing {
    mode: Option<GrantMode>,
    availability: Availability,
    admitted: AdmittedTarget,
    recorded: Option<GrantedSpace>,
}

impl Standing {
    const fn unverified() -> Self {
        Self {
            mode: None,
            availability: Availability::Core,
            admitted: AdmittedTarget::Installation,
            recorded: None,
        }
    }
}

async fn standing_locked(user_id: i64, connection_id: i64, tool: &Tool, target: Target) -> laravel::Result<Standing> {
    let key = tool.capability();
    match target {
        Target::Installation => {
            let mode = grants::standing_locked(user_id, connection_id, key, GrantScope::Installation).await?;
            Ok(Standing {
                mode,
                availability: modules::availability_locked(tool.owner()).await?,
                admitted: AdmittedTarget::Installation,
                recorded: None,
            })
        }
        Target::UnverifiedSpace => Ok(Standing::unverified()),
        Target::Space(id) => {
            let Some(mode) = grants::standing_locked(user_id, connection_id, key, GrantScope::Space(id)).await? else {
                return Ok(Standing::unverified());
            };
            let Some(name) = space_names(user_id, &[id.get()]).await?.into_iter().next() else {
                return Ok(Standing::unverified());
            };
            let space = GrantedSpace {
                id,
                name: name.1,
                capabilities: vec![key],
            };
            Ok(Standing {
                mode: Some(mode),
                availability: modules::availability_locked(tool.owner()).await?,
                admitted: if mode == GrantMode::Allow {
                    AdmittedTarget::One(space.clone())
                } else {
                    AdmittedTarget::Installation
                },
                recorded: Some(space),
            })
        }
        Target::EverySpace => {
            let rows = grants::in_spaces_locked(user_id, connection_id, vec![key.as_str()]).await?;
            let mode = [GrantMode::Allow, GrantMode::Ask, GrantMode::Deny]
                .into_iter()
                .find(|mode| rows.iter().any(|row| row.mode == *mode));
            let allowed: Vec<SpaceGrant> = rows.into_iter().filter(|row| row.mode == GrantMode::Allow).collect();
            Ok(Standing {
                mode,
                availability: modules::availability_locked(tool.owner()).await?,
                admitted: AdmittedTarget::EveryAllowed(granted_spaces(user_id, &allowed).await?),
                recorded: None,
            })
        }
        Target::Discovery => discovery_locked(user_id, connection_id, key).await,
    }
}

async fn discovery_locked(user_id: i64, connection_id: i64, key: CapabilityKey) -> laravel::Result<Standing> {
    let catalog = capabilities::catalog().await?;
    let through = catalog
        .find(key.as_str())
        .map_or(&[][..], Capability::discovered_through);
    let reachable: Vec<&Capability> = catalog
        .all()
        .iter()
        .filter(|capability| through.contains(&capability.scope()))
        .collect();
    let keys_in = |scope: Scope| {
        reachable
            .iter()
            .filter(|capability| capability.scope() == scope)
            .map(|capability| capability.key().as_str())
            .collect::<Vec<_>>()
    };
    let in_spaces: Vec<SpaceGrant> = grants::in_spaces_locked(user_id, connection_id, keys_in(Scope::Space))
        .await?
        .into_iter()
        .filter(SpaceGrant::is_reaching)
        .collect();
    let installation =
        grants::reaching_installation_locked(user_id, connection_id, keys_in(Scope::Installation)).await?;
    if in_spaces.is_empty() && installation.is_empty() {
        return Ok(Standing::unverified());
    }

    let owner_of = |capability_key: &str| {
        reachable
            .iter()
            .find(|capability| capability.key().as_str() == capability_key)
            .map(|capability| capability.owner())
    };
    let mut owners: Vec<Owner> = Vec::new();
    for capability_key in in_spaces
        .iter()
        .map(|grant| grant.capability)
        .chain(installation.iter().copied())
    {
        if let Some(owner) = owner_of(capability_key)
            && !owners.contains(&owner)
        {
            owners.push(owner);
        }
    }
    let mut on: Vec<Owner> = Vec::new();
    for owner in owners {
        if modules::availability_locked(owner).await? != Availability::Module(Switch::Off) {
            on.push(owner);
        }
    }
    let is_on = |capability_key: &str| owner_of(capability_key).is_some_and(|owner| on.contains(&owner));
    let usable: Vec<SpaceGrant> = in_spaces.into_iter().filter(|grant| is_on(grant.capability)).collect();
    let reaches = !usable.is_empty() || installation.iter().any(|capability_key| is_on(capability_key));

    Ok(Standing {
        mode: Some(GrantMode::Allow),
        availability: if reaches {
            Availability::Core
        } else {
            Availability::Module(Switch::Off)
        },
        admitted: AdmittedTarget::Discovery(granted_spaces(user_id, &usable).await?),
        recorded: None,
    })
}

async fn granted_spaces(user_id: i64, grants: &[SpaceGrant]) -> laravel::Result<Vec<GrantedSpace>> {
    let mut ids: Vec<i64> = grants.iter().map(|grant| grant.space_id).collect();
    ids.sort_unstable();
    ids.dedup();

    Ok(space_names(user_id, &ids)
        .await?
        .into_iter()
        .map(|(id, name)| GrantedSpace {
            id: SpaceId::new(id),
            name,
            capabilities: grants
                .iter()
                .filter(|grant| grant.space_id == id)
                .map(|grant| CapabilityKey::new(grant.capability))
                .collect(),
        })
        .collect())
}

async fn space_names(user_id: i64, ids: &[i64]) -> laravel::Result<Vec<(i64, String)>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    let rows = Space::query()
        .filter(Space::user_id.eq(user_id) & Space::id.is_in(ids.to_vec()))
        .order_by(Space::name_key.asc())
        .order_by(Space::id.asc())
        .get()
        .await?;

    Ok(rows.into_iter().map(|space| (space.id, space.name)).collect())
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
        return;
    }
    events::publish(InboxUpdated { user_id }).await;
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
