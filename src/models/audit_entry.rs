use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::capabilities::Capability;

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
    ApprovalUnavailable,
    InvalidInput,
    NotConfigured,
    NoRecipients,
    Unreachable,
    TimedOut,
    Internal,
}

#[model]
pub struct AuditEntry {
    pub id: i64,
    pub user_id: i64,
    pub connection_id: i64,
    pub capability: Option<Capability>,
    pub outcome: Option<Outcome>,
    pub reason: Option<Reason>,
    pub claimed_purpose: Option<String>,
    pub claimed_session: Option<String>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
}
