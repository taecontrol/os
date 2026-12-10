use std::collections::{BTreeSet, HashMap};

use laravel::container::{Container, Registrar};
use laravel::db::{self, Row};
use laravel::foundation::ServiceProvider;
use laravel::model::update;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::agents::{self, Named};
use crate::capabilities::{self, Catalog};
use crate::config::inbox::Inbox;
use crate::connections::{self, ConnectionRow};
use crate::events::{self, InboxUpdated};
use crate::models::{AuditEntry, Liveness, Outcome, Reason, Space};
use crate::notifications;

pub const DEFAULT_PAGE_SIZE: usize = 40;
pub const MAX_PAGE_SIZE: usize = 1_000;
pub const HOME_PREVIEW_SIZE: usize = 3;
pub const CONNECTION_PREVIEW_SIZE: usize = 2;
pub const INTERRUPTED_AFTER_SECONDS: i64 = 120;
pub const REAP_BATCH_SIZE: i64 = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Succeeded,
    Failed,
    Refused,
    InProgress,
    Interrupted,
}

impl Status {
    pub fn of(outcome: Option<Outcome>, started_at: Timestamp, now: Timestamp) -> Self {
        match outcome {
            Some(Outcome::Succeeded) => Self::Succeeded,
            Some(Outcome::Failed) => Self::Failed,
            Some(Outcome::Refused) => Self::Refused,
            None => {
                if now.as_second() - started_at.as_second() < INTERRUPTED_AFTER_SECONDS {
                    Self::InProgress
                } else {
                    Self::Interrupted
                }
            }
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryConnection {
    pub id: i64,
    pub name: String,
    pub client: &'static str,
    pub client_key: &'static str,
    pub liveness: Liveness,
    pub notifications_allowed: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryClaims {
    pub purpose: Option<String>,
    pub session: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryAgent {
    pub name: String,
    pub standing: AgentStanding,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStanding {
    Known,
    Deleted,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntrySpace {
    pub id: Option<i64>,
    pub name: String,
    pub deleted: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntrySummary {
    pub id: i64,
    pub connection: EntryConnection,
    pub capability: Option<String>,
    pub capability_title: Option<&'static str>,
    pub tool: Option<String>,
    pub tool_title: Option<&'static str>,
    pub status: Status,
    pub reason: Option<Reason>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    pub claims: EntryClaims,
    pub agent: Option<EntryAgent>,
    pub space: Option<EntrySpace>,
    pub position: i64,
    pub read: bool,
    pub notification: Option<notifications::Summary>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryDetail {
    pub id: i64,
    pub connection: EntryConnection,
    pub capability: Option<String>,
    pub capability_title: Option<&'static str>,
    pub tool: Option<String>,
    pub tool_title: Option<&'static str>,
    pub status: Status,
    pub reason: Option<Reason>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    pub claims: EntryClaims,
    pub agent: Option<EntryAgent>,
    pub space: Option<EntrySpace>,
    pub position: i64,
    pub read: bool,
    pub notification: Option<notifications::Detail>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxPage {
    pub data: Vec<EntrySummary>,
    pub next: Option<i64>,
    pub has_unread: bool,
}

pub async fn page(
    owner_id: i64,
    before: Option<i64>,
    limit: usize,
    now: Timestamp,
    connections: &[ConnectionRow],
) -> laravel::Result<InboxPage> {
    let mut query = AuditEntry::query().filter(AuditEntry::user_id.eq(owner_id));
    if let Some(cursor) = before {
        query = query.filter(AuditEntry::id.lt(cursor));
    }

    let mut rows = query
        .order_by(AuditEntry::id.desc())
        .limit((limit + 1) as u64)
        .get()
        .await?;

    let has_more = rows.len() > limit;
    if has_more {
        rows.truncate(limit);
    }
    let next = has_more.then(|| rows.last().map(|row| row.id)).flatten();
    let (data, has_unread) = tokio::try_join!(
        hydrate_summaries(owner_id, rows, now, connections),
        has_unread(owner_id)
    )?;

    Ok(InboxPage { data, next, has_unread })
}

pub async fn recent_for_home(
    owner_id: i64,
    now: Timestamp,
    connections: &[ConnectionRow],
) -> laravel::Result<Vec<EntrySummary>> {
    let rows = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner_id))
        .order_by(AuditEntry::id.desc())
        .limit(HOME_PREVIEW_SIZE as u64)
        .get()
        .await?;

    hydrate_summaries(owner_id, rows, now, connections).await
}

pub async fn recent_for_connection(
    owner_id: i64,
    connection_id: i64,
    now: Timestamp,
) -> laravel::Result<Vec<EntrySummary>> {
    let (rows, connection) = tokio::try_join!(
        AuditEntry::query()
            .filter(AuditEntry::user_id.eq(owner_id) & AuditEntry::connection_id.eq(connection_id))
            .order_by(AuditEntry::id.desc())
            .limit(CONNECTION_PREVIEW_SIZE as u64)
            .get(),
        connections::connection(owner_id, connection_id, now)
    )?;

    hydrate_summaries(owner_id, rows, now, connection.as_slice()).await
}

pub async fn entry(
    owner_id: i64,
    entry_id: i64,
    now: Timestamp,
    connections: &[ConnectionRow],
) -> laravel::Result<Option<EntryDetail>> {
    let (row, notification) = tokio::try_join!(
        AuditEntry::query()
            .filter(AuditEntry::user_id.eq(owner_id) & AuditEntry::id.eq(entry_id))
            .first(),
        notifications::detail(owner_id, entry_id)
    )?;
    let Some(row) = row else {
        return Ok(None);
    };
    let Some(connection) = connections
        .iter()
        .find(|connection| connection.id() == row.connection_id)
    else {
        return Ok(None);
    };

    let catalog = capabilities::catalog().await?;
    let rows = std::slice::from_ref(&row);
    let (live, signers) = tokio::try_join!(live_spaces(owner_id, rows), signers(owner_id, rows))?;

    Ok(Some(EntryDetail::from_parts(
        project_common(row, connection.into(), &catalog, &Known { live, signers }, now),
        notification,
    )))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marked {
    Read,
    Missing,
}

pub async fn mark_read(owner_id: i64, entry_id: i64) -> laravel::Result<Marked> {
    let changed = update!(AuditEntry::query().filter(
        AuditEntry::user_id.eq(owner_id) & AuditEntry::id.eq(entry_id) & AuditEntry::read_at.is_null()
    ) {
        read_at: Some(laravel::now().timestamp()),
    })
    .await?;
    if changed > 0 {
        events::publish(InboxUpdated { user_id: owner_id }).await;
        return Ok(Marked::Read);
    }

    let exists = AuditEntry::query()
        .use_write_connection()
        .filter(AuditEntry::user_id.eq(owner_id) & AuditEntry::id.eq(entry_id))
        .exists()
        .await?;

    Ok(if exists { Marked::Read } else { Marked::Missing })
}

pub async fn mark_read_through(owner_id: i64, position: i64) -> laravel::Result<Option<u64>> {
    let counter: Option<i64> = db::table("users")
        .use_write_connection()
        .filter(db::col("id").eq(owner_id))
        .value("inbox_position")
        .await?;
    if counter.is_none_or(|counter| position > counter) {
        return Ok(None);
    }

    let changed = update!(AuditEntry::query().filter(
        AuditEntry::user_id.eq(owner_id) & AuditEntry::inbox_position.le(position) & AuditEntry::read_at.is_null()
    ) {
        read_at: Some(laravel::now().timestamp()),
    })
    .await?;
    if changed > 0 {
        events::publish(InboxUpdated { user_id: owner_id }).await;
    }

    Ok(Some(changed))
}

pub async fn reap(retention_days: u32) -> laravel::Result<u64> {
    let cutoff = laravel::now()
        .minus((i64::from(retention_days) * 24).hours())
        .timestamp();
    let mut deleted = 0;

    loop {
        let batch = AuditEntry::query()
            .use_write_connection()
            .filter(AuditEntry::read_at.le(cutoff))
            .order_by(AuditEntry::id.asc())
            .limit(REAP_BATCH_SIZE as u64)
            .get()
            .await?;
        if batch.is_empty() {
            return Ok(deleted);
        }

        let ids: Vec<i64> = batch.iter().map(|row| row.id).collect();
        AuditEntry::query()
            .filter(AuditEntry::id.is_in(ids) & AuditEntry::read_at.le(cutoff))
            .delete()
            .await?;
        deleted += batch.len() as u64;

        let owners: BTreeSet<i64> = batch.iter().map(|row| row.user_id).collect();
        for user_id in owners {
            events::publish(InboxUpdated { user_id }).await;
        }

        if (batch.len() as i64) < REAP_BATCH_SIZE {
            return Ok(deleted);
        }
    }
}

pub async fn next_position(owner_id: i64) -> laravel::Result<i64> {
    let row: Option<Row> = db::query!(
        "UPDATE users SET inbox_position = inbox_position + 1 WHERE id = {owner_id} RETURNING inbox_position"
    )
    .update_returning()
    .await?;
    let Some(row) = row else {
        return Err(laravel::Error::msg("The Inbox owner no longer exists."));
    };

    row.try_get("inbox_position")
}

async fn has_unread(owner_id: i64) -> laravel::Result<bool> {
    AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner_id) & AuditEntry::read_at.is_null())
        .exists()
        .await
}

async fn hydrate_summaries(
    owner_id: i64,
    rows: Vec<AuditEntry>,
    now: Timestamp,
    connections: &[ConnectionRow],
) -> laravel::Result<Vec<EntrySummary>> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }

    let connections: HashMap<i64, &ConnectionRow> = connections
        .iter()
        .map(|connection| (connection.id(), connection))
        .collect();
    let entry_ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let (mut summaries, live, signers) = tokio::try_join!(
        notifications::summaries(owner_id, &entry_ids),
        live_spaces(owner_id, &rows),
        signers(owner_id, &rows)
    )?;
    let catalog = capabilities::catalog().await?;
    let known = Known { live, signers };

    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let connection = *connections.get(&row.connection_id)?;
            let notification = summaries.remove(&row.id);
            Some(EntrySummary::from_parts(
                project_common(row, connection.into(), &catalog, &known, now),
                notification,
            ))
        })
        .collect())
}

struct CommonEntry {
    id: i64,
    connection: EntryConnection,
    capability: Option<String>,
    capability_title: Option<&'static str>,
    tool: Option<String>,
    tool_title: Option<&'static str>,
    status: Status,
    reason: Option<Reason>,
    started_at: Timestamp,
    finished_at: Option<Timestamp>,
    space: Option<EntrySpace>,
    claims: EntryClaims,
    agent: Option<EntryAgent>,
    position: i64,
    read: bool,
}

impl EntrySummary {
    fn from_parts(common: CommonEntry, notification: Option<notifications::Summary>) -> Self {
        Self {
            id: common.id,
            connection: common.connection,
            capability: common.capability,
            capability_title: common.capability_title,
            tool: common.tool,
            tool_title: common.tool_title,
            status: common.status,
            reason: common.reason,
            started_at: common.started_at,
            finished_at: common.finished_at,
            space: common.space,
            claims: common.claims,
            agent: common.agent,
            position: common.position,
            read: common.read,
            notification,
        }
    }
}

impl EntryDetail {
    fn from_parts(common: CommonEntry, notification: Option<notifications::Detail>) -> Self {
        Self {
            id: common.id,
            connection: common.connection,
            capability: common.capability,
            capability_title: common.capability_title,
            tool: common.tool,
            tool_title: common.tool_title,
            status: common.status,
            reason: common.reason,
            started_at: common.started_at,
            finished_at: common.finished_at,
            space: common.space,
            claims: common.claims,
            agent: common.agent,
            position: common.position,
            read: common.read,
            notification,
        }
    }
}

struct Known {
    live: HashMap<i64, String>,
    signers: HashMap<i64, Named>,
}

fn project_common(
    row: AuditEntry,
    connection: EntryConnection,
    catalog: &Catalog,
    known: &Known,
    now: Timestamp,
) -> CommonEntry {
    CommonEntry {
        id: row.id,
        connection,
        capability_title: title_of(catalog, row.capability.as_deref()),
        tool_title: tool_title_of(catalog, row.capability.as_deref(), row.tool.as_deref()),
        capability: row.capability,
        tool: row.tool,
        status: Status::of(row.outcome, row.started_at, now),
        reason: row.reason,
        started_at: row.started_at,
        finished_at: row.finished_at,
        space: space_of(&known.live, row.space_id, row.space_name.as_deref()),
        agent: agent_of(&known.signers, row.claimed_agent_id, row.claimed_agent_name),
        claims: EntryClaims {
            purpose: row.claimed_purpose,
            session: row.claimed_session,
        },
        position: row.inbox_position,
        read: row.read_at.is_some(),
    }
}

async fn live_spaces(owner_id: i64, rows: &[AuditEntry]) -> laravel::Result<HashMap<i64, String>> {
    let ids: Vec<i64> = rows.iter().filter_map(|row| row.space_id).collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }

    Ok(Space::query()
        .use_write_connection()
        .filter(Space::user_id.eq(owner_id) & Space::id.is_in(ids))
        .get()
        .await?
        .into_iter()
        .map(|space| (space.id, space.name))
        .collect())
}

async fn signers(owner_id: i64, rows: &[AuditEntry]) -> laravel::Result<HashMap<i64, Named>> {
    agents::named_by_id(owner_id, rows.iter().filter_map(|row| row.claimed_agent_id).collect()).await
}

fn agent_of(signers: &HashMap<i64, Named>, id: Option<i64>, snapshot: Option<String>) -> Option<EntryAgent> {
    let Some(id) = id else {
        return snapshot.map(|name| EntryAgent {
            name,
            standing: AgentStanding::Unknown,
        });
    };
    Some(match signers.get(&id) {
        Some(named) => EntryAgent {
            name: named.name.clone(),
            standing: if named.deleted {
                AgentStanding::Deleted
            } else {
                AgentStanding::Known
            },
        },
        None => EntryAgent {
            name: snapshot.unwrap_or_default(),
            standing: AgentStanding::Deleted,
        },
    })
}

fn space_of(live: &HashMap<i64, String>, id: Option<i64>, snapshot: Option<&str>) -> Option<EntrySpace> {
    let id = id?;
    Some(match live.get(&id) {
        Some(name) => EntrySpace {
            id: Some(id),
            name: name.clone(),
            deleted: false,
        },
        None => EntrySpace {
            id: None,
            name: snapshot.unwrap_or_default().to_owned(),
            deleted: true,
        },
    })
}

fn title_of(catalog: &Catalog, capability: Option<&str>) -> Option<&'static str> {
    capability
        .and_then(|key| catalog.find(key))
        .map(|capability| capability.title())
}

fn tool_title_of(catalog: &Catalog, capability: Option<&str>, tool: Option<&str>) -> Option<&'static str> {
    let capability = capability?;
    tool.and_then(|name| catalog.tool(name))
        .filter(|entry| entry.capability().as_str() == capability)
        .map(|entry| entry.title())
}

pub struct Provider;

impl ServiceProvider for Provider {
    fn register(&self, app: &mut Registrar) {
        app.schedule().call(reap_scheduled).daily();
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        app.config()
            .section::<Inbox>()
            .retention_days()
            .map(|_| ())
            .map_err(|problem| laravel::Error::msg(format!("OS refuses to start: {problem}.")))
    }
}

async fn reap_scheduled() -> laravel::Result<()> {
    let retention_days = match laravel::config().section::<Inbox>().retention_days() {
        Ok(days) => days,
        Err(problem) => {
            tracing::error!(%problem, "OS skipped deleting read Inbox entries");
            return Ok(());
        }
    };

    match reap(retention_days).await {
        Ok(deleted) => tracing::info!(deleted, retention_days, "OS deleted read Inbox entries past retention"),
        Err(error) => tracing::error!(%error, "OS could not delete read Inbox entries past retention"),
    }
    Ok(())
}
