use laravel::model::model;
use laravel::time::Timestamp;

#[model]
pub struct Space {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    #[serde(skip)]
    pub name_key: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
