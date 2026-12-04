use laravel::auth::Authenticated;
use laravel::container::Inject;
use laravel::inertia::{self, Page, props};

use crate::agents;
use crate::clients::Client;
use crate::models::User;
use crate::oauth;
use crate::push::PushKey;

#[laravel::auth::page(home)]
pub async fn show(Authenticated(user): Authenticated<User>, push_key: Inject<PushKey>) -> laravel::Result<Page> {
    let now = laravel::now().timestamp();

    Ok(inertia::render(
        "Home",
        props! {
            account => user.id,
            name => &user.name,
            email => &user.email,
            connections => agents::connections(user.id, now).await?,
            checkedAt => now,
            mcpUrl => oauth::resource(),
            clients => Client::catalog(),
            pushKey => push_key.public(),
        },
    ))
}
