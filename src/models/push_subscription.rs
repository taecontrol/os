use laravel::model::model;
use laravel::time::Timestamp;

#[model]
pub struct PushSubscription {
    pub id: i64,
    pub user_id: i64,
    #[serde(skip)]
    pub endpoint: String,
    #[serde(skip)]
    pub p256dh: String,
    #[serde(skip)]
    pub auth: String,
    #[default]
    pub revision: i64,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
