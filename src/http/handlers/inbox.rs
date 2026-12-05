use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::agents;
use crate::inbox::{self, DEFAULT_PAGE_SIZE};
use crate::models::User;

#[laravel::query]
pub struct InboxFilter {
    before: Option<i64>,
}

pub async fn index(
    Authenticated(user): Authenticated<User>,
    Query(filter): Query<InboxFilter>,
) -> laravel::Result<Page> {
    let now = laravel::now().timestamp();
    let entries = inbox::page(user.id, filter.before, DEFAULT_PAGE_SIZE, now).await?;
    let connections = agents::connections(user.id, now).await?;

    Ok(inertia::render(
        "Inbox",
        props! {
            account => user.id,
            entries => entries,
            connections => connections,
            selectedEntry => Option::<inbox::EntryDetail>::None,
            deepLink => false,
            checkedAt => now,
        },
    )
    .with_header("cache-control", "private, no-store"))
}

pub async fn show(Authenticated(user): Authenticated<User>, Params(id): Params<i64>) -> laravel::Result<Page> {
    let now = laravel::now().timestamp();
    let Some(selected) = inbox::entry(user.id, id, now).await? else {
        laravel::abort!(404);
    };
    let entries = inbox::page(user.id, None, DEFAULT_PAGE_SIZE, now).await?;
    let connections = agents::connections(user.id, now).await?;

    Ok(inertia::render(
        "Inbox",
        props! {
            account => user.id,
            entries => entries,
            connections => connections,
            selectedEntry => Some(selected),
            deepLink => true,
            checkedAt => now,
        },
    )
    .with_header("cache-control", "private, no-store"))
}
