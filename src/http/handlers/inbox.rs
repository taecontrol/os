use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::agents;
use crate::inbox::{self, DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE};
use crate::models::User;

#[laravel::query]
pub struct InboxFilter {
    before: Option<i64>,
    limit: Option<usize>,
}

fn clamped_limit(requested: Option<usize>) -> usize {
    requested
        .unwrap_or(DEFAULT_PAGE_SIZE)
        .clamp(DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE)
}

pub async fn index(
    Authenticated(user): Authenticated<User>,
    Query(filter): Query<InboxFilter>,
) -> laravel::Result<Page> {
    let now = laravel::now().timestamp();
    let limit = clamped_limit(filter.limit);
    let entries = inbox::page(user.id, filter.before, limit, now).await?;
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

pub async fn show(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<i64>,
    Query(filter): Query<InboxFilter>,
) -> laravel::Result<Page> {
    let now = laravel::now().timestamp();
    let Some(selected) = inbox::entry(user.id, id, now).await? else {
        laravel::abort!(404);
    };
    let limit = clamped_limit(filter.limit);
    let entries = inbox::page(user.id, filter.before, limit, now).await?;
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
