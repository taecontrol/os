use laravel::model::model;
use laravel::time::Timestamp;

#[model]
pub struct Agent {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    #[serde(skip)]
    pub name_key: String,
    pub created_by_connection_id: Option<i64>,
    pub deleted_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
