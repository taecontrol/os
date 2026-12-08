use std::collections::HashMap;
use std::fmt;

use laravel::db::{self, Builder, col, values};
use laravel::time::Timestamp;
use serde::{Serialize, Serializer};

use super::recall;
use super::text::{self, Body, Tags, Terms, Title};
use crate::config::database::reserve_sqlite_writer;
use crate::events::{self, NotesUpdated};
use crate::gate::Admission;
use crate::models::{Connection, Liveness, Space, User};

const PAGE_COLUMNS: [&str; 10] = [
    "notes.user_id",
    "notes.id",
    "notes.space_id",
    "notes.title",
    "notes.body",
    "notes.version",
    "notes.created_by_connection_id",
    "notes.edited_by_connection_id",
    "notes.created_at",
    "notes.updated_at",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct NoteId(i64);

impl NoteId {
    pub fn parse(id: i64) -> Option<Self> {
        (id > 0).then_some(Self(id))
    }

    pub const fn get(self) -> i64 {
        self.0
    }
}

#[derive(Clone, Debug)]
pub struct Within {
    user_id: i64,
    spaces: Option<Vec<i64>>,
}

impl Within {
    pub const fn owner(user: &User) -> Self {
        Self {
            user_id: user.id,
            spaces: None,
        }
    }

    pub fn admitted(admission: &Admission) -> Self {
        Self {
            user_id: admission.user_id,
            spaces: Some(admission.space_ids()),
        }
    }

    #[must_use]
    pub fn narrowed(self, space: Option<i64>) -> Self {
        let Some(space) = space else {
            return self;
        };
        let spaces = match self.spaces {
            None => vec![space],
            Some(spaces) => spaces.into_iter().filter(|id| *id == space).collect(),
        };
        Self {
            user_id: self.user_id,
            spaces: Some(spaces),
        }
    }

    pub(super) fn notes(&self) -> Builder {
        db::table("notes")
            .use_write_connection()
            .filter(col("notes.user_id").eq(self.user_id))
            .when_some(self.spaces.clone(), |query, spaces| {
                query.filter(col("notes.space_id").is_in(spaces))
            })
    }

    pub(super) fn matching(&self, patterns: &[String], tags: &Tags) -> Builder {
        let mut query = self.notes();
        for pattern in patterns {
            query = query.filter(db::raw!("notes.search_key LIKE {pattern} ESCAPE '!'"));
        }
        for tag in tags.as_slice() {
            let tagged = db::table("note_tags").filter(
                col("note_tags.user_id").eq(self.user_id)
                    & col("note_tags.note_id").eq(col("notes.id"))
                    & col("note_tags.tag").eq(tag.as_str()),
            );
            query = query.filter(db::exists(tagged));
        }
        query
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Author {
    User,
    Connection(i64),
}

impl Author {
    pub(super) const fn of(connection_id: Option<i64>) -> Self {
        match connection_id {
            Some(id) => Self::Connection(id),
            None => Self::User,
        }
    }

    pub(super) const fn connection_id(self) -> Option<i64> {
        match self {
            Self::User => None,
            Self::Connection(id) => Some(id),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SpaceRef {
    pub id: i64,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct InSpace {
    user_id: i64,
    space: SpaceRef,
    author: Author,
}

impl InSpace {
    pub fn admitted(admission: &Admission) -> Option<Self> {
        let space = admission.space()?;
        Some(Self {
            user_id: admission.user_id,
            space: SpaceRef {
                id: space.id.get(),
                name: space.name.clone(),
            },
            author: Author::Connection(admission.connection_id),
        })
    }

    pub fn owned(space: &Space) -> Self {
        Self {
            user_id: space.user_id,
            space: SpaceRef {
                id: space.id,
                name: space.name.clone(),
            },
            author: Author::User,
        }
    }

    pub(super) const fn user_id(&self) -> i64 {
        self.user_id
    }

    pub(super) fn space(&self) -> &SpaceRef {
        &self.space
    }

    pub(super) const fn author(&self) -> Author {
        self.author
    }

    pub(super) fn note(&self, id: NoteId) -> Builder {
        db::table("notes")
            .filter(col("user_id").eq(self.user_id) & col("space_id").eq(self.space.id) & col("id").eq(id.0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    updated_at: Timestamp,
    id: i64,
}

impl Cursor {
    pub fn parse(raw: &str) -> Option<Self> {
        let (micros, id) = raw.split_once('.')?;
        let is_number =
            |part: &str| !part.is_empty() && part.len() <= 19 && part.bytes().all(|byte| byte.is_ascii_digit());
        if !is_number(micros) || !is_number(id) {
            return None;
        }
        let id: i64 = id.parse().ok().filter(|id| *id > 0)?;
        let updated_at = Timestamp::from_microsecond(micros.parse().ok()?).ok()?;

        Some(Self { updated_at, id })
    }

    fn after(row: &Loaded) -> Self {
        Self {
            updated_at: row.updated_at,
            id: row.id,
        }
    }
}

impl fmt::Display for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.updated_at.as_microsecond(), self.id)
    }
}

impl Serialize for Cursor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub terms: Terms,
    pub tags: Tags,
    pub limit: u64,
    pub after: Option<Cursor>,
}

#[derive(Clone, Debug)]
pub struct Draft {
    pub title: Title,
    pub body: Body,
    pub tags: Tags,
}

#[derive(Clone, Debug, Default)]
pub struct Patch {
    pub title: Option<Title>,
    pub body: Option<Body>,
    pub tags: Option<Tags>,
}

impl Patch {
    pub const fn is_empty(&self) -> bool {
        self.title.is_none() && self.body.is_none() && self.tags.is_none()
    }
}

#[derive(Clone, Debug)]
pub struct Note {
    pub id: NoteId,
    pub space: SpaceRef,
    pub title: String,
    pub body: String,
    pub tags: Vec<String>,
    pub version: i64,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub created_by: Author,
    pub edited_by: Author,
}

#[derive(Clone, Debug)]
pub struct Summary {
    pub id: NoteId,
    pub space: SpaceRef,
    pub title: String,
    pub excerpt: String,
    pub tags: Vec<String>,
    pub version: i64,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub created_by: Author,
    pub edited_by: Author,
}

#[derive(Clone, Debug)]
pub struct Found {
    pub notes: Vec<Summary>,
    pub next: Option<Cursor>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Receipt {
    pub id: NoteId,
    pub space: SpaceRef,
    pub version: i64,
    pub updated_at: Timestamp,
}

#[derive(Clone, Debug, Serialize)]
pub struct Removed {
    pub id: NoteId,
    pub space: SpaceRef,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Written<T> {
    Done(T),
    NotFound,
    VersionConflict,
}

#[derive(Clone, Debug)]
pub struct NamedConnection {
    pub name: String,
    pub liveness: Liveness,
}

#[derive(db::FromRow)]
struct JoinedRow {
    id: i64,
    space_id: i64,
    space_name: String,
    title: String,
    body: String,
    version: i64,
    created_by_connection_id: Option<i64>,
    edited_by_connection_id: Option<i64>,
    created_at: Timestamp,
    updated_at: Timestamp,
    tag: Option<String>,
}

struct Loaded {
    id: i64,
    space: SpaceRef,
    title: String,
    body: String,
    version: i64,
    created_by_connection_id: Option<i64>,
    edited_by_connection_id: Option<i64>,
    created_at: Timestamp,
    updated_at: Timestamp,
    tags: Vec<String>,
}

impl Loaded {
    fn summary(self, terms: &Terms, passage_start: Option<usize>) -> Summary {
        Summary {
            id: NoteId(self.id),
            excerpt: text::excerpt_with_passage(&self.body, terms, passage_start),
            tags: self.tags,
            space: self.space,
            title: self.title,
            version: self.version,
            created_at: self.created_at,
            updated_at: self.updated_at,
            created_by: Author::of(self.created_by_connection_id),
            edited_by: Author::of(self.edited_by_connection_id),
        }
    }
}

fn collapse(rows: Vec<JoinedRow>) -> Vec<Loaded> {
    let mut loaded: Vec<Loaded> = Vec::new();
    for row in rows {
        if let Some(last) = loaded.last_mut()
            && last.id == row.id
        {
            if let Some(tag) = row.tag {
                last.tags.push(tag);
            }
            continue;
        }
        let mut tags = Vec::new();
        if let Some(tag) = row.tag {
            tags.push(tag);
        }
        loaded.push(Loaded {
            id: row.id,
            space: SpaceRef {
                id: row.space_id,
                name: row.space_name,
            },
            title: row.title,
            body: row.body,
            version: row.version,
            created_by_connection_id: row.created_by_connection_id,
            edited_by_connection_id: row.edited_by_connection_id,
            created_at: row.created_at,
            updated_at: row.updated_at,
            tags,
        });
    }
    for item in &mut loaded {
        item.tags.sort();
    }
    loaded
}

#[derive(db::FromRow)]
struct Current {
    title: String,
    body: String,
    version: i64,
}

#[derive(db::FromRow)]
struct Stamp {
    version: i64,
    updated_at: Timestamp,
}

#[derive(db::FromRow)]
struct Submitted {
    id: i64,
    space_id: i64,
    title: String,
    body: String,
    version: i64,
    edited_by_connection_id: Option<i64>,
    updated_at: Timestamp,
}

pub async fn search(within: &Within, filter: &Filter) -> laravel::Result<Found> {
    let mut query = within.matching(&filter.terms.patterns(), &filter.tags);
    if let Some(after) = filter.after {
        query = query.filter(
            col("notes.updated_at").lt(after.updated_at)
                | (col("notes.updated_at").eq(after.updated_at) & col("notes.id").lt(after.id)),
        );
    }

    let page = query
        .select(PAGE_COLUMNS)
        .order_by(col("notes.updated_at").desc())
        .order_by(col("notes.id").desc())
        .limit(filter.limit + 1);

    let joined: Vec<JoinedRow> = db::table(db::sub(page, "page"))
        .use_write_connection()
        .join(
            "spaces",
            col("spaces.user_id").eq(col("page.user_id")) & col("spaces.id").eq(col("page.space_id")),
        )
        .left_join(
            "note_tags",
            col("note_tags.user_id").eq(col("page.user_id")) & col("note_tags.note_id").eq(col("page.id")),
        )
        .select((
            "page.id",
            "page.space_id",
            col("spaces.name").alias("space_name"),
            "page.title",
            "page.body",
            "page.version",
            "page.created_by_connection_id",
            "page.edited_by_connection_id",
            "page.created_at",
            "page.updated_at",
            "note_tags.tag",
        ))
        .order_by(col("page.updated_at").desc())
        .order_by(col("page.id").desc())
        .get()
        .await?;

    let mut rows = collapse(joined);
    let next = if rows.len() as u64 > filter.limit {
        rows.truncate(usize::try_from(filter.limit).unwrap_or(usize::MAX));
        rows.last().map(Cursor::after)
    } else {
        None
    };

    let notes = rows.into_iter().map(|row| row.summary(&filter.terms, None)).collect();

    Ok(Found { notes, next })
}

pub(super) async fn summaries(
    within: &Within,
    ids: &[i64],
    terms: &Terms,
    tags: &Tags,
    passage_starts: &HashMap<i64, usize>,
) -> laravel::Result<Vec<Summary>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let joined: Vec<JoinedRow> = within
        .matching(&terms.phrase_patterns(), tags)
        .filter(col("notes.id").is_in(ids.to_vec()))
        .join(
            "spaces",
            col("spaces.user_id").eq(col("notes.user_id")) & col("spaces.id").eq(col("notes.space_id")),
        )
        .left_join(
            "note_tags",
            col("note_tags.user_id").eq(col("notes.user_id")) & col("note_tags.note_id").eq(col("notes.id")),
        )
        .select((
            "notes.id",
            "notes.space_id",
            col("spaces.name").alias("space_name"),
            "notes.title",
            "notes.body",
            "notes.version",
            "notes.created_by_connection_id",
            "notes.edited_by_connection_id",
            "notes.created_at",
            "notes.updated_at",
            "note_tags.tag",
        ))
        .order_by(col("notes.id").asc())
        .get()
        .await?;

    let mut loaded: HashMap<i64, Loaded> = collapse(joined).into_iter().map(|row| (row.id, row)).collect();
    Ok(ids
        .iter()
        .filter_map(|id| loaded.remove(id))
        .map(|row| {
            let start = passage_starts.get(&row.id).copied();
            row.summary(terms, start)
        })
        .collect())
}

pub async fn get(within: &Within, id: NoteId) -> laravel::Result<Option<Note>> {
    let joined: Vec<JoinedRow> = within
        .notes()
        .filter(col("notes.id").eq(id.0))
        .join(
            "spaces",
            col("spaces.user_id").eq(col("notes.user_id")) & col("spaces.id").eq(col("notes.space_id")),
        )
        .left_join(
            "note_tags",
            col("note_tags.user_id").eq(col("notes.user_id")) & col("note_tags.note_id").eq(col("notes.id")),
        )
        .select((
            "notes.id",
            "notes.space_id",
            col("spaces.name").alias("space_name"),
            "notes.title",
            "notes.body",
            "notes.version",
            "notes.created_by_connection_id",
            "notes.edited_by_connection_id",
            "notes.created_at",
            "notes.updated_at",
            "note_tags.tag",
        ))
        .get()
        .await?;

    let Some(row) = collapse(joined).into_iter().next() else {
        return Ok(None);
    };

    Ok(Some(Note {
        id: NoteId(row.id),
        space: row.space,
        tags: row.tags,
        title: row.title,
        body: row.body,
        version: row.version,
        created_at: row.created_at,
        updated_at: row.updated_at,
        created_by: Author::of(row.created_by_connection_id),
        edited_by: Author::of(row.edited_by_connection_id),
    }))
}

pub async fn tags(within: &Within) -> laravel::Result<Vec<String>> {
    let mut query = db::table("note_tags")
        .use_write_connection()
        .filter(col("note_tags.user_id").eq(within.user_id));
    if within.spaces.is_some() {
        query = query.filter(col("note_tags.note_id").is_in(within.notes().select(["notes.id"])));
    }
    let mut tags: Vec<String> = query
        .select(["note_tags.tag"])
        .distinct()
        .order_by("note_tags.tag")
        .pluck("tag")
        .await?;
    tags.sort();
    Ok(tags)
}

pub async fn count(within: &Within) -> laravel::Result<u64> {
    within.notes().count().await
}

pub async fn create(place: &InSpace, draft: &Draft) -> laravel::Result<Receipt> {
    create_once(place, draft, None).await
}

pub async fn create_once(place: &InSpace, draft: &Draft, submission_key: Option<&str>) -> laravel::Result<Receipt> {
    let search_key = text::search_key(draft.title.as_str(), draft.body.as_str());
    let author = place.author.connection_id();

    let (receipt, rewritten) = db::transaction_with_attempts(3, async |_| {
        reserve_sqlite_writer().await?;
        let now = laravel::now().timestamp();
        if let Some(key) = submission_key {
            let inserted = db::table("notes")
                .insert_or_ignore(values! {
                    user_id: place.user_id,
                    space_id: place.space.id,
                    title: draft.title.as_str(),
                    body: draft.body.as_str(),
                    search_key: search_key.as_str(),
                    version: 1_i64,
                    created_by_connection_id: author,
                    edited_by_connection_id: author,
                    submission_key: key,
                    created_at: now,
                    updated_at: now,
                })
                .await?;
            let saved: Submitted = db::table("notes")
                .use_write_connection()
                .filter(col("user_id").eq(place.user_id) & col("submission_key").eq(key))
                .lock_for_update()
                .select([
                    "id",
                    "space_id",
                    "title",
                    "body",
                    "version",
                    "edited_by_connection_id",
                    "updated_at",
                ])
                .first()
                .await?
                .ok_or_else(|| {
                    laravel::Error::msg("A submitted note vanished inside the transaction that wrote it.")
                })?;
            if inserted == 1 {
                insert_tags(place.user_id, saved.id, &draft.tags).await?;
                return Ok((
                    Receipt {
                        id: NoteId(saved.id),
                        space: place.space.clone(),
                        version: saved.version,
                        updated_at: saved.updated_at,
                    },
                    true,
                ));
            }
            let mut existing_tags: Vec<String> = db::table("note_tags")
                .use_write_connection()
                .filter(col("user_id").eq(place.user_id) & col("note_id").eq(saved.id))
                .select(["tag"])
                .pluck("tag")
                .await?;
            existing_tags.sort();
            let same_content = saved.space_id == place.space.id
                && saved.title == draft.title.as_str()
                && saved.body == draft.body.as_str()
                && existing_tags == draft.tags.names();
            if same_content {
                return Ok((
                    Receipt {
                        id: NoteId(saved.id),
                        space: place.space.clone(),
                        version: saved.version,
                        updated_at: saved.updated_at,
                    },
                    false,
                ));
            }
            if saved.version == 1 && saved.edited_by_connection_id.is_none() {
                let rewritten = saved.title != draft.title.as_str() || saved.body != draft.body.as_str();
                let updated = db::table("notes")
                    .filter(col("user_id").eq(place.user_id) & col("id").eq(saved.id) & col("version").eq(1_i64))
                    .update(values! {
                        space_id: place.space.id,
                        title: draft.title.as_str(),
                        body: draft.body.as_str(),
                        search_key: search_key.as_str(),
                        updated_at: now,
                    })
                    .await?;
                if updated == 1 {
                    if rewritten {
                        forget_meaning(place.user_id, saved.id).await?;
                    }
                    db::table("note_tags")
                        .filter(col("user_id").eq(place.user_id) & col("note_id").eq(saved.id))
                        .delete()
                        .await?;
                    insert_tags(place.user_id, saved.id, &draft.tags).await?;
                    return Ok((
                        Receipt {
                            id: NoteId(saved.id),
                            space: place.space.clone(),
                            version: 1,
                            updated_at: now,
                        },
                        rewritten,
                    ));
                }
            }
        }

        let id = db::table("notes")
            .insert_get_id(
                values! {
                    user_id: place.user_id,
                    space_id: place.space.id,
                    title: draft.title.as_str(),
                    body: draft.body.as_str(),
                    search_key: search_key.as_str(),
                    version: 1_i64,
                    created_by_connection_id: author,
                    edited_by_connection_id: author,
                    created_at: now,
                    updated_at: now,
                },
                "id",
            )
            .await?;
        insert_tags(place.user_id, id, &draft.tags).await?;

        Ok((receipt(place, NoteId(id)).await?, true))
    })
    .await?;

    if rewritten {
        recall::note_changed(place.user_id, receipt.id).await;
    }
    events::publish(NotesUpdated { user_id: place.user_id }).await;
    Ok(receipt)
}

pub async fn update(
    place: &InSpace,
    id: NoteId,
    expected_version: i64,
    patch: &Patch,
) -> laravel::Result<Written<Receipt>> {
    let (written, rewritten) = db::transaction_with_attempts(3, async |_| {
        reserve_sqlite_writer().await?;
        let current: Option<Current> = place
            .note(id)
            .lock_for_update()
            .select(["title", "body", "version"])
            .first()
            .await?;
        let Some(current) = current else {
            return Ok((Written::NotFound, false));
        };
        if current.version != expected_version {
            return Ok((Written::VersionConflict, false));
        }

        let title = patch.title.as_ref().map_or(current.title.as_str(), Title::as_str);
        let body = patch.body.as_ref().map_or(current.body.as_str(), Body::as_str);
        let rewritten = title != current.title || body != current.body;
        let search_key = text::search_key(title, body);
        let updated = place
            .note(id)
            .filter(col("version").eq(expected_version))
            .update(values! {
                title: title,
                body: body,
                search_key: search_key.as_str(),
                version: col("version") + 1,
                edited_by_connection_id: place.author.connection_id(),
                updated_at: laravel::now().timestamp(),
            })
            .await?;
        if updated != 1 {
            return Ok((Written::VersionConflict, false));
        }
        if rewritten {
            forget_meaning(place.user_id, id.0).await?;
        }
        if let Some(tags) = &patch.tags {
            db::table("note_tags")
                .filter(col("user_id").eq(place.user_id) & col("note_id").eq(id.0))
                .delete()
                .await?;
            insert_tags(place.user_id, id.0, tags).await?;
        }

        Ok((Written::Done(receipt(place, id).await?), rewritten))
    })
    .await?;

    if rewritten && matches!(written, Written::Done(_)) {
        recall::note_changed(place.user_id, id).await;
    }
    if matches!(written, Written::Done(_)) {
        events::publish(NotesUpdated { user_id: place.user_id }).await;
    }
    Ok(written)
}

pub async fn delete(place: &InSpace, id: NoteId, expected_version: i64) -> laravel::Result<Written<Removed>> {
    let (written, claim_ids) = db::transaction_with_attempts(3, async |_| {
        reserve_sqlite_writer().await?;
        let version: Option<i64> = place.note(id).lock_for_update().value("version").await?;
        let Some(version) = version else {
            return Ok((Written::NotFound, Vec::new()));
        };
        if version != expected_version {
            return Ok((Written::VersionConflict, Vec::new()));
        }

        let claim_ids: Vec<String> = db::table("note_attachments")
            .filter(col("user_id").eq(place.user_id) & col("note_id").eq(id.0))
            .pluck("claim_id")
            .await?;

        let deleted = place
            .note(id)
            .filter(col("version").eq(expected_version))
            .delete()
            .await?;
        if deleted != 1 {
            return Ok((Written::VersionConflict, Vec::new()));
        }

        Ok((
            Written::Done(Removed {
                id,
                space: place.space.clone(),
            }),
            claim_ids,
        ))
    })
    .await?;

    if !claim_ids.is_empty() && matches!(written, Written::Done(_)) {
        let keys: Vec<String> = claim_ids
            .iter()
            .map(|claim_id| crate::storage_claims::object_key(claim_id))
            .collect();
        crate::storage_claims::delete_objects(&keys).await;
    }
    if matches!(written, Written::Done(_)) {
        events::publish(NotesUpdated { user_id: place.user_id }).await;
    }

    Ok(written)
}

pub async fn connections_named(user_id: i64, authors: &[Author]) -> laravel::Result<HashMap<i64, NamedConnection>> {
    let mut ids: Vec<i64> = authors.iter().filter_map(|author| author.connection_id()).collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }

    let now = laravel::now().timestamp();
    let rows = Connection::query()
        .use_write_connection()
        .filter(Connection::user_id.eq(user_id) & Connection::id.is_in(ids))
        .get()
        .await?;

    Ok(rows
        .into_iter()
        .map(|connection| {
            let liveness = connection.liveness(now);
            (
                connection.id,
                NamedConnection {
                    name: connection.name,
                    liveness,
                },
            )
        })
        .collect())
}

async fn forget_meaning(user_id: i64, note_id: i64) -> laravel::Result<()> {
    db::table("note_embeddings")
        .filter(col("user_id").eq(user_id) & col("note_id").eq(note_id))
        .delete()
        .await?;

    Ok(())
}

async fn insert_tags(user_id: i64, note_id: i64, tags: &Tags) -> laravel::Result<()> {
    if tags.as_slice().is_empty() {
        return Ok(());
    }
    let rows: Vec<_> = tags
        .as_slice()
        .iter()
        .map(|tag| {
            values! {
                user_id: user_id,
                note_id: note_id,
                tag: tag.as_str(),
            }
        })
        .collect();
    db::table("note_tags").insert(rows).await?;

    Ok(())
}

async fn receipt(place: &InSpace, id: NoteId) -> laravel::Result<Receipt> {
    let stamp: Stamp = place
        .note(id)
        .select(["version", "updated_at"])
        .first()
        .await?
        .ok_or_else(|| laravel::Error::msg("A note vanished inside the transaction that wrote it."))?;

    Ok(Receipt {
        id,
        space: place.space.clone(),
        version: stamp.version,
        updated_at: stamp.updated_at,
    })
}
