use laravel::model::model;
use laravel::time::Timestamp;

#[model]
pub struct Notification {
    pub id: i64,
    pub user_id: i64,
    pub audit_entry_id: i64,
    pub message: String,
    pub details: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
