use laravel::auth::Authenticated;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::http::handlers::push_subscriptions::PushAddress;
use crate::models::User;
use crate::push;

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(address): Valid<PushAddress>,
) -> laravel::Result<Json<Value>> {
    let held = push::holds(user.id, &address.endpoint).await?;

    Ok(Json(json!({ "held": held })))
}
