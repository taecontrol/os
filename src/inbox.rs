use std::collections::HashMap;

use laravel::time::Timestamp;
use serde::Serialize;

use crate::capabilities::{self, Catalog};
use crate::grants;
use crate::models::{AuditEntry, Connection, Liveness, Outcome, Reason, Space};
use crate::notifications;

pub const DEFAULT_PAGE_SIZE: usize = 40;
pub const MAX_PAGE_SIZE: usize = 1_000;
pub const HOME_PREVIEW_SIZE: usize = 3;
pub const CONNECTION_PREVIEW_SIZE: usize = 2;
pub const INTERRUPTED_AFTER_SECONDS: i64 = 120;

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
    pub space: Option<EntrySpace>,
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
    pub space: Option<EntrySpace>,
    pub notification: Option<notifications::Detail>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxPage {
    pub data: Vec<EntrySummary>,
    pub next: Option<i64>,
}

pub async fn page(owner_id: i64, before: Option<i64>, limit: usize, now: Timestamp) -> laravel::Result<InboxPage> {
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
    let data = hydrate_summaries(owner_id, rows, now).await?;

    Ok(InboxPage { data, next })
}

pub async fn recent_for_home(owner_id: i64, now: Timestamp) -> laravel::Result<Vec<EntrySummary>> {
    let rows = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner_id))
        .order_by(AuditEntry::id.desc())
        .limit(HOME_PREVIEW_SIZE as u64)
        .get()
        .await?;

    hydrate_summaries(owner_id, rows, now).await
}

pub async fn recent_for_connection(
    owner_id: i64,
    connection_id: i64,
    now: Timestamp,
) -> laravel::Result<Vec<EntrySummary>> {
    let rows = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner_id) & AuditEntry::connection_id.eq(connection_id))
        .order_by(AuditEntry::id.desc())
        .limit(CONNECTION_PREVIEW_SIZE as u64)
        .get()
        .await?;

    hydrate_summaries(owner_id, rows, now).await
}

pub async fn entry(owner_id: i64, entry_id: i64, now: Timestamp) -> laravel::Result<Option<EntryDetail>> {
    let Some(row) = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner_id) & AuditEntry::id.eq(entry_id))
        .first()
        .await?
    else {
        return Ok(None);
    };

    let Some(connection) = Connection::query()
        .filter(Connection::user_id.eq(owner_id) & Connection::id.eq(row.connection_id))
        .first()
        .await?
    else {
        return Ok(None);
    };

    let allowed = grants::notifications_allowed_by_connection(owner_id).await?;
    let notification = notifications::detail(owner_id, row.id).await?;
    let catalog = capabilities::catalog().await?;
    let live = live_spaces(owner_id, std::slice::from_ref(&row)).await?;

    Ok(Some(EntryDetail::from_parts(
        project_common(row, &connection, &allowed, &catalog, &live, now),
        notification,
    )))
}

async fn hydrate_summaries(owner_id: i64, rows: Vec<AuditEntry>, now: Timestamp) -> laravel::Result<Vec<EntrySummary>> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }

    let connection_ids: Vec<i64> = rows.iter().map(|row| row.connection_id).collect();
    let connections: HashMap<i64, Connection> = Connection::query()
        .filter(Connection::user_id.eq(owner_id) & Connection::id.is_in(connection_ids))
        .get()
        .await?
        .into_iter()
        .map(|connection| (connection.id, connection))
        .collect();

    let allowed = grants::notifications_allowed_by_connection(owner_id).await?;
    let entry_ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let mut summaries = notifications::summaries(owner_id, &entry_ids).await?;
    let catalog = capabilities::catalog().await?;
    let live = live_spaces(owner_id, &rows).await?;

    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let connection = connections.get(&row.connection_id)?;
            let notification = summaries.remove(&row.id);
            Some(EntrySummary::from_parts(
                project_common(row, connection, &allowed, &catalog, &live, now),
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
            notification,
        }
    }
}

fn project_common(
    row: AuditEntry,
    connection: &Connection,
    allowed: &HashMap<i64, bool>,
    catalog: &Catalog,
    live: &HashMap<i64, String>,
    now: Timestamp,
) -> CommonEntry {
    CommonEntry {
        id: row.id,
        connection: EntryConnection {
            id: connection.id,
            name: connection.name.clone(),
            client: connection.client.name(),
            client_key: connection.client.key(),
            liveness: connection.liveness(now),
            notifications_allowed: allowed.get(&connection.id).copied().unwrap_or(false),
        },
        capability_title: title_of(catalog, row.capability.as_deref()),
        tool_title: tool_title_of(catalog, row.capability.as_deref(), row.tool.as_deref()),
        capability: row.capability,
        tool: row.tool,
        status: Status::of(row.outcome, row.started_at, now),
        reason: row.reason,
        started_at: row.started_at,
        finished_at: row.finished_at,
        space: space_of(live, row.space_id, row.space_name.as_deref()),
        claims: EntryClaims {
            purpose: row.claimed_purpose,
            session: row.claimed_session,
        },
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
