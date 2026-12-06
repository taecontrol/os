use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::Serialize;

use super::KEY;
use super::store::{self, Author, Cursor, Filter, NoteId, SpaceRef, Summary, Within};
use super::text::{Tags, Terms};
use crate::models::{Liveness, User};
use crate::modules::{self, Switch};
use crate::spaces;

const PAGE_SIZE: u64 = 30;

pub fn routes(route: &mut Router) {
    route.get("/notes", index);
    route.get("/notes/{note}", show);
}

#[laravel::query]
pub struct NotesQuery {
    query: Option<String>,
    space: Option<i64>,
    tag: Option<String>,
    cursor: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    id: NoteId,
    title: String,
    excerpt: String,
    space: SpaceRef,
    tags: Vec<String>,
    updated_at: Timestamp,
}

impl From<Summary> for Listed {
    fn from(summary: Summary) -> Self {
        Self {
            id: summary.id,
            title: summary.title,
            excerpt: summary.excerpt,
            space: summary.space,
            tags: summary.tags,
            updated_at: summary.updated_at,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Filters {
    query: String,
    space: Option<i64>,
    tag: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Byline {
    You,
    Connection { name: String, status: Liveness },
    Removed,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    id: NoteId,
    title: String,
    body: String,
    space: SpaceRef,
    tags: Vec<String>,
    edited: bool,
    created_at: Timestamp,
    updated_at: Timestamp,
    created_by: Byline,
    edited_by: Byline,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeSummary {
    count: u64,
    paused: bool,
}

pub async fn index(Authenticated(user): Authenticated<User>, Query(query): Query<NotesQuery>) -> laravel::Result<Page> {
    let spaces = spaces::listed(user.id).await?;
    let missing_space = query
        .space
        .is_some_and(|id| !spaces.iter().any(|listed| listed.id == id));
    let tags = query
        .tag
        .as_deref()
        .and_then(|tag| Tags::filters(&[tag]).ok())
        .unwrap_or_default();
    let raw_query = query.query.unwrap_or_default();
    let within = Within::owner(&user).narrowed(query.space);
    let filter = Filter {
        terms: Terms::within_limits(&raw_query),
        tags,
        limit: PAGE_SIZE,
        after: query.cursor.as_deref().and_then(Cursor::parse),
    };
    let (notes, next_cursor, available_tags) = if missing_space {
        (Vec::new(), None, Vec::new())
    } else {
        let found = store::search(&within, &filter).await?;
        let notes: Vec<Listed> = found.notes.into_iter().map(Listed::from).collect();
        let available_tags = store::tags(&within).await?;
        (notes, found.next, available_tags)
    };

    let page = inertia::render(
        "Notes/Index",
        props! {
            account => user.id,
            nextCursor => next_cursor,
            total => store::count(&Within::owner(&user)).await?,
            spaces => spaces,
            tags => available_tags,
            filters => Filters {
                query: raw_query,
                space: query.space,
                tag: filter.tags.names().into_iter().next(),
            },
            paused => is_paused().await?,
            checkedAt => laravel::now().timestamp(),
        },
    )
    .with_header("cache-control", "private, no-store");
    let page = if missing_space {
        page.with("notes", notes)
    } else {
        page.with("notes", inertia::merge(notes))
    };

    Ok(page)
}

pub async fn show(Authenticated(user): Authenticated<User>, Params(id): Params<i64>) -> laravel::Result<Page> {
    let Some(id) = NoteId::parse(id) else {
        laravel::abort!(404);
    };
    let Some(note) = store::get(&Within::owner(&user), id).await? else {
        laravel::abort!(404);
    };
    let named = store::connections_named(user.id, &[note.created_by, note.edited_by]).await?;
    let byline = |author: Author| match author {
        Author::User => Byline::You,
        Author::Connection(id) => named.get(&id).map_or(Byline::Removed, |connection| Byline::Connection {
            name: connection.name.clone(),
            status: connection.liveness,
        }),
    };
    let shown = Shown {
        id: note.id,
        created_by: byline(note.created_by),
        edited_by: byline(note.edited_by),
        edited: note.version > 1,
        title: note.title,
        body: note.body,
        space: note.space,
        tags: note.tags,
        created_at: note.created_at,
        updated_at: note.updated_at,
    };

    Ok(inertia::render(
        "Notes/Show",
        props! {
            account => user.id,
            note => shown,
            paused => is_paused().await?,
            checkedAt => laravel::now().timestamp(),
        },
    )
    .with_header("cache-control", "private, no-store"))
}

pub async fn home(user: &User) -> laravel::Result<Option<HomeSummary>> {
    let Some(switch) = modules::installed_switch(KEY).await? else {
        return Ok(None);
    };

    Ok(Some(HomeSummary {
        count: store::count(&Within::owner(user)).await?,
        paused: switch == Switch::Off,
    }))
}

async fn is_paused() -> laravel::Result<bool> {
    Ok(modules::installed_switch(KEY).await? != Some(Switch::On))
}
