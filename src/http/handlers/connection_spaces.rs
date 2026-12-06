use laravel::auth::Authenticated;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::grants;
use crate::http::handlers::space_grants;
use crate::inbox;
use crate::models::User;
use crate::spaces::{self, SpaceId};

pub async fn index(Authenticated(user): Authenticated<User>, Params(id): Params<i64>) -> laravel::Result<Response> {
    let Some(grants) = grants::space_permissions(user.id, id).await? else {
        laravel::abort!(404);
    };
    let access = json!({
        "connectionId": id,
        "spaces": spaces::listed(user.id).await?,
        "grants": grants,
        "capabilities": spaces::capabilities().await?,
        "recent": inbox::recent_for_connection(user.id, id, laravel::now().timestamp()).await?,
    });

    Ok(Json::<Value>(access).with_header("cache-control", "private, no-store"))
}

pub async fn destroy(
    Authenticated(user): Authenticated<User>,
    Params((connection_id, space_id)): Params<(i64, i64)>,
    request: Request,
) -> laravel::Result<Response> {
    let json = space_grants::wants_json(&request);

    space_grants::respond(
        grants::clear_space(user.id, connection_id, SpaceId::new(space_id)).await?,
        json,
    )
}
