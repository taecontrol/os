use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};

use crate::agents;
use crate::clients::Client;
use crate::models::User;
use crate::oauth;

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    Ok(inertia::render(
        "Connections",
        props! {
            account => user.id,
            connections => agents::connections(user.id).await?,
            mcpUrl => oauth::resource(),
            clients => Client::catalog(),
        },
    ))
}
