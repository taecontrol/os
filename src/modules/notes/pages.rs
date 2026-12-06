use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::validation::{InvalidInput, ValidRequest, invalid};
use serde::Serialize;
use serde_json::json;

use super::KEY;
use super::store::{self, Author, Cursor, Draft, Filter, InSpace, NoteId, Patch, SpaceRef, Summary, Within, Written};
use super::text::{Body, Problem, Tags, Terms, Title};
use crate::http::handlers::space_grants;
use crate::models::{Liveness, User};
use crate::modules::{self, Switch};
use crate::spaces;

const PAGE_SIZE: u64 = 30;

pub fn routes(route: &mut Router) {
    route.get("/notes", index);
    route.get("/notes/new", create);
    route.get("/notes/{note}", show);
}

pub fn write_routes(route: &mut Router) {
    route.post("/notes", store);
    route.patch("/notes/{note}", update);
    route.delete("/notes/{note}", destroy);
}

#[laravel::query]
pub struct NotesQuery {
    query: Option<String>,
    space: Option<i64>,
    tag: Option<String>,
    cursor: Option<String>,
}

#[laravel::query]
pub struct NewNoteQuery {
    space: Option<i64>,
}

#[laravel::input]
#[validate(authenticated)]
pub struct NewNote {
    space: Option<i64>,
    title: Option<String>,
    body: Option<String>,
    tags: Option<Vec<String>>,
    submission_key: Option<String>,
}

#[laravel::input]
#[validate(authenticated)]
pub struct NoteChanges {
    #[validate(required, min_value(1))]
    expected_version: Option<i64>,
    title: Option<String>,
    body: Option<String>,
    tags: Option<Vec<String>>,
}

#[laravel::input]
#[validate(authenticated)]
pub struct NoteRemoval {
    #[validate(required, min_value(1))]
    expected_version: Option<i64>,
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
    version: i64,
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
    let page = if missing_space || query.cursor.is_none() {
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
        version: note.version,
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
            tags => inertia::optional(async move || store::tags(&Within::owner(&user)).await),
            paused => is_paused().await?,
            checkedAt => laravel::now().timestamp(),
        },
    )
    .with_header("cache-control", "private, no-store"))
}

pub async fn create(
    Authenticated(user): Authenticated<User>,
    Query(query): Query<NewNoteQuery>,
    request: Request,
) -> laravel::Result<Response> {
    let spaces = spaces::listed(user.id).await?;
    if space_grants::wants_json(&request) {
        return Ok(private_json(json!({ "spaces": spaces })));
    }
    let space = query
        .space
        .filter(|id| spaces.iter().any(|listed| listed.id == *id))
        .or_else(|| spaces.first().map(|listed| listed.id));

    Ok(inertia::render(
        "Notes/New",
        props! {
            account => user.id,
            space => space,
            spaces => spaces,
            tags => store::tags(&Within::owner(&user)).await?,
            paused => is_paused().await?,
        },
    )
    .with_header("cache-control", "private, no-store")
    .with_header("vary", "Accept, X-Requested-With, X-Inertia")
    .into_response())
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    input: ValidRequest<NewNote>,
) -> laravel::Result<Response> {
    let expects_json = space_grants::wants_json(input.request());
    let space = match input.space {
        Some(id) => spaces::find(user.id, id).await?,
        None => None,
    };
    let content = parsed(input.title.as_deref(), input.body.as_deref(), input.tags.as_deref());
    let Some(space) = space else {
        let mut errors = content.err().unwrap_or_default();
        errors.add("space", "Choose one of your Spaces for this note.");
        return Err(errors.into());
    };
    let (title, body, tags) = content.map_err(laravel::Error::from)?;
    let submission_key = valid_submission_key(input.submission_key.as_deref());

    let receipt = store::create_once(&InSpace::owned(&space), &Draft { title, body, tags }, submission_key).await?;

    if expects_json {
        return Ok(private_json(json!({ "id": receipt.id.get() })));
    }
    Ok(Redirect::to(format!("/notes/{}", receipt.id.get())).into_response())
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<i64>,
    Valid(input): Valid<NoteChanges>,
) -> laravel::Result<Redirect> {
    let owned = owned_place(&user, id).await?;
    let patch = parsed_patch(input.title.as_deref(), input.body.as_deref(), input.tags.as_deref())
        .map_err(laravel::Error::from)?;
    if patch.is_empty() {
        invalid!(title => "Change at least one field before saving.");
    }

    match store::update(
        &owned.place,
        owned.id,
        input.expected_version.unwrap_or_default(),
        &patch,
    )
    .await?
    {
        Written::Done(receipt) => Ok(Redirect::to(format!("/notes/{}", receipt.id.get()))),
        Written::VersionConflict => {
            invalid!(expected_version => "This note changed while you were editing it.");
        }
        Written::NotFound => laravel::abort!(404),
    }
}

pub async fn destroy(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<i64>,
    Valid(input): Valid<NoteRemoval>,
) -> laravel::Result<Redirect> {
    let owned = owned_place(&user, id).await?;

    match store::delete(&owned.place, owned.id, input.expected_version.unwrap_or_default()).await? {
        Written::Done(_) => Ok(Redirect::to("/notes")),
        Written::VersionConflict => {
            invalid!(expected_version => "This note changed since you opened it. Check it, then delete it again.");
        }
        Written::NotFound => laravel::abort!(404),
    }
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

struct OwnedPlace {
    id: NoteId,
    place: InSpace,
}

async fn owned_place(user: &User, id: i64) -> laravel::Result<OwnedPlace> {
    let Some(id) = NoteId::parse(id) else {
        laravel::abort!(404);
    };
    let Some(note) = store::get(&Within::owner(user), id).await? else {
        laravel::abort!(404);
    };
    let Some(space) = spaces::find(user.id, note.space.id).await? else {
        laravel::abort!(404);
    };

    Ok(OwnedPlace {
        id,
        place: InSpace::owned(&space),
    })
}

fn parsed(
    title: Option<&str>,
    body: Option<&str>,
    tags: Option<&[String]>,
) -> Result<(Title, Body, Tags), InvalidInput> {
    let title = Title::parse(title.unwrap_or_default());
    let body = Body::parse(body.unwrap_or_default());
    let tags = Tags::parse(tags.unwrap_or_default());

    let mut errors = InvalidInput::new();
    for (field, result) in [
        ("title", title.as_ref().err()),
        ("body", body.as_ref().err()),
        ("tags", tags.as_ref().err()),
    ] {
        if let Some(problem) = result {
            errors.add(field, Problem::explanation(problem));
        }
    }

    match (title, body, tags) {
        (Ok(title), Ok(body), Ok(tags)) => Ok((title, body, tags)),
        _ => Err(errors),
    }
}

fn parsed_patch(title: Option<&str>, body: Option<&str>, tags: Option<&[String]>) -> Result<Patch, InvalidInput> {
    let mut errors = InvalidInput::new();
    let title = match title {
        Some(raw) => match Title::parse(raw) {
            Ok(valid) => Some(valid),
            Err(problem) => {
                errors.add("title", Problem::explanation(&problem));
                None
            }
        },
        None => None,
    };
    let body = match body {
        Some(raw) => match Body::parse(raw) {
            Ok(valid) => Some(valid),
            Err(problem) => {
                errors.add("body", Problem::explanation(&problem));
                None
            }
        },
        None => None,
    };
    let tags = match tags {
        Some(raw) => match Tags::parse(raw) {
            Ok(valid) => Some(valid),
            Err(problem) => {
                errors.add("tags", Problem::explanation(&problem));
                None
            }
        },
        None => None,
    };
    if !errors.is_empty() {
        return Err(errors);
    }

    Ok(Patch { title, body, tags })
}

fn valid_submission_key(raw: Option<&str>) -> Option<&str> {
    let key = raw?.trim();
    if (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        Some(key)
    } else {
        None
    }
}

fn private_json(payload: serde_json::Value) -> Response {
    (
        [
            ("cache-control", "private, no-store"),
            ("vary", "Accept, X-Requested-With, X-Inertia"),
        ],
        Json(payload),
    )
        .into_response()
}

async fn is_paused() -> laravel::Result<bool> {
    Ok(modules::installed_switch(KEY).await? != Some(Switch::On))
}
