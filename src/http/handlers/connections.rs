use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::agents;
use crate::clients::Client;
use crate::events::Changes;
use crate::models::User;
use crate::oauth;

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let now = laravel::now().timestamp();
    let changes = Changes::of(user.id);

    Ok(inertia::render(
        "Connections",
        props! {
            account => user.id,
            connections => inertia::live(agents::connections(user.id, now).await?, changes.connections()?),
            selectedConnectionId => Option::<i64>::None,
            checkedAt => inertia::live(now, changes.connections()?),
            mcpUrl => oauth::resource(),
            clients => Client::catalog(),
        },
    )
    .with_header("cache-control", "private, no-store"))
}

pub async fn show(Authenticated(user): Authenticated<User>, Params(id): Params<i64>) -> laravel::Result<Page> {
    let now = laravel::now().timestamp();
    if !agents::exists(user.id, id).await? {
        laravel::abort!(404);
    }
    let changes = Changes::of(user.id);

    Ok(inertia::render(
        "Connections",
        props! {
            account => user.id,
            connections => inertia::live(agents::connections(user.id, now).await?, changes.connections()?),
            selectedConnectionId => Some(id),
            checkedAt => inertia::live(now, changes.connections()?),
            mcpUrl => oauth::resource(),
            clients => Client::catalog(),
        },
    )
    .with_header("cache-control", "private, no-store"))
}
