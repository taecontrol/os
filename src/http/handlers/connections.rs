use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::agents;
use crate::clients::Client;
use crate::inbox;
use crate::models::User;
use crate::oauth;

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let now = laravel::now().timestamp();

    Ok(inertia::render(
        "Connections",
        props! {
            account => user.id,
            connections => agents::connections(user.id, now).await?,
            recentEntries => inbox::page(user.id, None, 20, now).await?.data,
            selectedConnectionId => Option::<i64>::None,
            checkedAt => now,
            mcpUrl => oauth::resource(),
            clients => Client::catalog(),
        },
    )
    .with_header("cache-control", "private, no-store"))
}

pub async fn show(Authenticated(user): Authenticated<User>, Params(id): Params<i64>) -> laravel::Result<Page> {
    let now = laravel::now().timestamp();
    if agents::connection(user.id, id, now).await?.is_none() {
        laravel::abort!(404);
    }

    Ok(inertia::render(
        "Connections",
        props! {
            account => user.id,
            connections => agents::connections(user.id, now).await?,
            recentEntries => inbox::recent_for_connection(user.id, id, now).await?,
            selectedConnectionId => Some(id),
            checkedAt => now,
            mcpUrl => oauth::resource(),
            clients => Client::catalog(),
        },
    )
    .with_header("cache-control", "private, no-store"))
}
