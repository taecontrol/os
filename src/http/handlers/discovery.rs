use laravel::prelude::*;
use serde_json::Value;

use crate::oauth;

pub async fn protected_resource() -> Json<Value> {
    Json(oauth::protected_resource_metadata())
}

pub async fn authorization_server() -> Json<Value> {
    Json(oauth::authorization_server_metadata())
}
