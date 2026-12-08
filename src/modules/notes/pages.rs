use laravel::auth::Authenticated;
use laravel::http::UploadedFile;
use laravel::http::middleware::{LimitBody, LimitUploads, Timeout};
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::validation::{InvalidInput, ValidRequest, invalid};
use serde::Serialize;
use serde_json::json;

use super::KEY;
use super::attachments::{
    self, Attached, AttachmentId, Bytes, FileName, Incoming, NameError, RemovedOutcome, UploadKey,
};
use super::store::{self, Author, Cursor, Draft, Filter, InSpace, NoteId, Patch, SpaceRef, Summary, Within, Written};
use super::text::{Body, Problem, Tags, Terms, Title};
use crate::events::Changes;
use crate::http::handlers::space_grants;
use crate::models::{Liveness, User};
use crate::modules::{self, ModuleKey, Switch};
use crate::spaces;

const PAGE_SIZE: u64 = 30;

pub fn routes(route: &mut Router) {
    route.get("/notes", index);
    route.get("/notes/new", create);
    route.get("/notes/{note}", show);
    route.get("/notes/{note}/attachments/{attachment}", download_attachment);
}

pub fn write_routes(uploads: LimitUploads) -> impl FnOnce(&mut Router) + 'static {
    move |route: &mut Router| {
        route.post("/notes", store);
        route.patch("/notes/{note}", update);
        route.delete("/notes/{note}", destroy);
        route.post("/notes/{note}/attachments", attach_file).middleware((
            uploads,
            LimitBody::bytes(8_192),
            Timeout::after(5.minutes()),
        ));
        route.delete("/notes/{note}/attachments/{attachment}", detach_file);
    }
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

#[laravel::input]
#[validate(authenticated)]
pub struct NewAttachment {
    #[validate(required)]
    file: UploadedFile,
    filename: Option<String>,
    submission_key: Option<String>,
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

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ShownAttachment {
    id: AttachmentId,
    filename: String,
    media_type: String,
    size_bytes: i64,
    created_at: Timestamp,
    added_by: Byline,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeSummary {
    count: u64,
    paused: bool,
}

pub async fn index(Authenticated(user): Authenticated<User>, Query(query): Query<NotesQuery>) -> laravel::Result<Page> {
    let owned = Within::owner(&user);
    let (spaces, paused) = tokio::try_join!(spaces::listed(user.id), is_paused())?;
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
        let (found, available_tags) = tokio::try_join!(store::search(&within, &filter), store::tags(&within))?;
        let notes: Vec<Listed> = found.notes.into_iter().map(Listed::from).collect();
        (notes, found.next, available_tags)
    };

    let changes = Changes::of(user.id);
    let page = inertia::render(
        "Notes/Index",
        props! {
            account => user.id,
            nextCursor => next_cursor,
            total => inertia::lazy(async move || store::count(&owned).await).live(changes.notes()?),
            spaces => inertia::live(spaces, changes.spaces()?),
            tags => inertia::live(available_tags, changes.notes()?),
            filters => Filters {
                query: raw_query,
                space: query.space,
                tag: filter.tags.names().into_iter().next(),
            },
            paused => paused,
            checkedAt => inertia::live(laravel::now().timestamp(), changes.notes()?).live(changes.spaces()?),
        },
    )
    .with_header("cache-control", "private, no-store");
    let page = if missing_space || query.cursor.is_none() {
        page.with("notes", inertia::live(notes, changes.notes()?).live(changes.spaces()?))
    } else {
        page.with("notes", inertia::merge(notes))
    };

    Ok(page)
}

pub async fn show(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<i64>,
    request: Request,
) -> laravel::Result<Page> {
    let Some(id) = NoteId::parse(id) else {
        laravel::abort!(404);
    };
    let upload_key = request.header("x-upload-key").and_then(UploadKey::parse);
    let within = Within::owner(&user);
    let (note, confirmed_upload, listed_attachments, paused) = tokio::try_join!(
        store::get(&within, id),
        async {
            match &upload_key {
                Some(key) => attachments::find_owner_upload(user.id, id, key).await,
                None => Ok(None),
            }
        },
        attachments::list(&within, id),
        is_paused()
    )?;
    let Some(note) = note else {
        laravel::abort!(404);
    };
    let mut authors = vec![note.created_by, note.edited_by];
    authors.extend(listed_attachments.iter().map(|attachment| attachment.added_by));
    let named = store::connections_named(user.id, &authors).await?;
    let byline = |author: Author| match author {
        Author::User => Byline::You,
        Author::Connection(id) => named.get(&id).map_or(Byline::Removed, |connection| Byline::Connection {
            name: connection.name.clone(),
            status: connection.liveness,
        }),
    };
    let shown_attachments: Vec<ShownAttachment> = listed_attachments
        .into_iter()
        .map(|attachment| ShownAttachment {
            id: attachment.id,
            filename: attachment.filename,
            media_type: attachment.media_type,
            size_bytes: attachment.size_bytes,
            created_at: attachment.created_at,
            added_by: byline(attachment.added_by),
        })
        .collect();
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
            attachments => shown_attachments,
            attachmentMaxBytes => attachments::max_bytes(),
            confirmedUpload => confirmed_upload,
            tags => inertia::optional(async move || store::tags(&Within::owner(&user)).await),
            paused => paused,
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
    if space_grants::wants_json(&request) {
        let spaces = spaces::listed(user.id).await?;
        return Ok(private_json(json!({ "spaces": spaces })));
    }
    let within = Within::owner(&user);
    let (spaces, tags, paused) = tokio::try_join!(spaces::listed(user.id), store::tags(&within), is_paused())?;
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
            tags => tags,
            paused => paused,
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

pub async fn attach_file(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<i64>,
    input: ValidRequest<NewAttachment>,
) -> laravel::Result<Response> {
    let expects_json = space_grants::wants_json(input.request());
    let (body, _) = input.into_parts();
    let owned = owned_place(&user, id).await?;
    let raw_name = body.filename.as_deref().unwrap_or_else(|| body.file.client_name());
    let name = match FileName::parse(raw_name) {
        Ok(name) => name,
        Err(NameError::Empty) => invalid!(file => "Choose a file with a valid name."),
        Err(NameError::TooLong) => invalid!(file => "File names can be at most 255 characters."),
    };
    let upload_key = body.submission_key.as_deref().and_then(UploadKey::parse);

    match attachments::attach(
        &owned.place,
        owned.id,
        Incoming {
            name,
            bytes: Bytes::Received(body.file),
            upload_key,
            check_module_on: true,
        },
    )
    .await?
    {
        Attached::New(info) | Attached::AlreadyAttached(info) => {
            if expects_json {
                Ok(private_json(json!({ "id": info.id.get() })))
            } else {
                Ok(Redirect::to(format!("/notes/{}", owned.id.get())).into_response())
            }
        }
        Attached::TooLarge { max_bytes } => {
            invalid!(file => format!("Files can be up to {}.", format_size(max_bytes)));
        }
        Attached::NoteFull => {
            invalid!(file => format!(
                "A note can have at most {} attachments.",
                attachments::ATTACHMENTS_PER_NOTE_MAX
            ));
        }
        Attached::NoteMissing => laravel::abort!(404),
        Attached::ModulePaused => Err(laravel::abort_with(
            409,
            "Notes is turned off on this OS right now, so nothing was changed. Your data is kept, and you can still read it.",
        )),
        Attached::Expired => Err(laravel::abort_with(
            408,
            "The upload took too long to finish. Try attaching the file again.",
        )),
    }
}

pub async fn detach_file(
    Authenticated(user): Authenticated<User>,
    Params((note_id, attachment_id)): Params<(i64, i64)>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(attachment_id) = AttachmentId::parse(attachment_id) else {
        laravel::abort!(404);
    };
    let owned = owned_place(&user, note_id).await?;

    match attachments::remove(&owned.place, attachment_id, Some(owned.id), true).await? {
        RemovedOutcome::Done(_) => {
            if space_grants::wants_json(&request) {
                Ok(private_json(json!({ "removed": true })))
            } else {
                Ok(Redirect::to(format!("/notes/{}", owned.id.get())).into_response())
            }
        }
        RemovedOutcome::NotFound => laravel::abort!(404),
        RemovedOutcome::ModulePaused => Err(laravel::abort_with(
            409,
            "Notes is turned off on this OS right now, so nothing was changed. Your data is kept, and you can still read it.",
        )),
    }
}

pub async fn download_attachment(
    Authenticated(user): Authenticated<User>,
    Params((note_id, attachment_id)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let (Some(note_id), Some(attachment_id)) = (NoteId::parse(note_id), AttachmentId::parse(attachment_id)) else {
        laravel::abort!(404);
    };
    let Some(stored) = attachments::find_for_note(&Within::owner(&user), note_id, attachment_id).await? else {
        laravel::abort!(404);
    };

    attachments::download(&stored)
}

fn format_size(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    const KIB: u64 = 1024;
    if bytes >= MIB {
        if bytes.is_multiple_of(MIB) {
            format!("{} MB", bytes / MIB)
        } else {
            format!("{:.1} MB", bytes as f64 / MIB as f64)
        }
    } else if bytes >= KIB {
        format!("{} KB", bytes / KIB)
    } else {
        format!("{bytes} B")
    }
}

pub async fn home(user: &User, on: &[ModuleKey]) -> laravel::Result<Option<HomeSummary>> {
    let Some(switch) = modules::switch_among(KEY, on).await? else {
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
