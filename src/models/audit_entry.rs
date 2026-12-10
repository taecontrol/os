use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Succeeded,
    Failed,
    Refused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    ConnectionRevoked,
    ConnectionExpired,
    ClientBlocked,
    NotGranted,
    DeniedByGrant,
    ModuleOff,
    ApprovalUnavailable,
    InvalidInput,
    NotConfigured,
    NoRecipients,
    Unreachable,
    TimedOut,
    NotFound,
    VersionConflict,
    UnknownAgent,
    AlreadyExists,
    LimitReached,
    Internal,
}

#[model]
pub struct AuditEntry {
    pub id: i64,
    pub user_id: i64,
    pub connection_id: i64,
    pub capability: Option<String>,
    pub tool: Option<String>,
    pub outcome: Option<Outcome>,
    pub reason: Option<Reason>,
    pub claimed_purpose: Option<String>,
    pub claimed_session: Option<String>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    pub space_id: Option<i64>,
    pub space_name: Option<String>,
    pub inbox_position: i64,
    pub read_at: Option<Timestamp>,
    pub claimed_agent_id: Option<i64>,
    pub claimed_agent_name: Option<String>,
}
