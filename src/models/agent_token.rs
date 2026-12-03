use laravel::model::model;
use laravel::time::Timestamp;

#[model]
pub struct AgentToken {
    pub id: i64,
    pub user_id: i64,
    pub connection_id: i64,
    #[serde(skip)]
    pub hash: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
