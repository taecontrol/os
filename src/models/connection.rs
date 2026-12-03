use laravel::model::model;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::clients::Client;

#[model]
pub struct Connection {
    pub id: i64,
    pub user_id: i64,
    pub client: Client,
    pub name: String,
    pub expires_at: Timestamp,
    pub revoked_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Liveness {
    Active,
    Blocked,
    Ended,
    Revoked,
}

impl Connection {
    pub fn liveness(&self, now: Timestamp) -> Liveness {
        if self.revoked_at.is_some() {
            Liveness::Revoked
        } else if self.expires_at <= now {
            Liveness::Ended
        } else if !self.client.is_allowed() {
            Liveness::Blocked
        } else {
            Liveness::Active
        }
    }
}
