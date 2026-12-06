use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum GrantMode {
    Allow,
    Ask,
    Deny,
}

#[model]
pub struct Grant {
    pub id: i64,
    pub user_id: i64,
    pub connection_id: i64,
    pub capability: String,
    pub mode: GrantMode,
    pub space_id: Option<i64>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
