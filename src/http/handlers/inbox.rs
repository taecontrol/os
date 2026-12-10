use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::connections;
use crate::events::Changes;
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
    let connections = connections::connections(user.id, now).await?;
    let entries = inbox::page(user.id, filter.before, limit, now, &connections).await?;
    let changes = Changes::of(user.id);

    Ok(inertia::render(
        "Inbox",
        props! {
            account => user.id,
            entries => inertia::live(entries, changes.inbox()?).live(changes.agents()?),
            connections => inertia::live(connections, changes.connections()?),
            selectedEntry => Option::<inbox::EntryDetail>::None,
            deepLink => false,
            checkedAt => inertia::live(now, changes.inbox()?).live(changes.connections()?),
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
    let connections = connections::connections(user.id, now).await?;
    let Some(selected) = inbox::entry(user.id, id, now, &connections).await? else {
        laravel::abort!(404);
    };
    let limit = clamped_limit(filter.limit);
    let owner_id = user.id;
    let listed = connections.clone();
    let changes = Changes::of(user.id);

    Ok(inertia::render(
        "Inbox",
        props! {
            account => user.id,
            entries => inertia::lazy(async move || inbox::page(owner_id, filter.before, limit, now, &listed).await)
                .live(changes.inbox()?)
                .live(changes.agents()?),
            connections => inertia::live(connections, changes.connections()?),
            selectedEntry => inertia::live(Some(selected), changes.agents()?),
            deepLink => true,
            checkedAt => inertia::live(now, changes.inbox()?).live(changes.connections()?),
        },
    )
    .with_header("cache-control", "private, no-store"))
}
