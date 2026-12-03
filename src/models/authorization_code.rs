use laravel::model::model;
use laravel::time::Timestamp;

use crate::clients::Client;

#[model]
pub struct AuthorizationCode {
    pub id: i64,
    pub user_id: i64,
    #[serde(skip)]
    pub hash: String,
    pub client: Client,
    pub redirect_uri: String,
    pub code_challenge: String,
    pub connection_name: String,
    pub lifetime_days: i16,
    pub expires_at: Timestamp,
    pub redeemed_at: Option<Timestamp>,
    pub connection_id: Option<i64>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
