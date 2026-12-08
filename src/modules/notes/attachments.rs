use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use laravel::db::{self, col, values};
use laravel::http::{Response, UploadedFile};
use laravel::prelude::*;
use laravel::storage;
use laravel::time::Timestamp;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use unicode_normalization::UnicodeNormalization;

use super::KEY;
use super::store::{Author, InSpace, NoteId, SpaceRef, Within};
use crate::capabilities::Owner;
use crate::config::database::reserve_sqlite_writer;
use crate::config::notes::Notes;
use crate::events::{self, NotesUpdated};
use crate::gate::{Availability, is_bidi_control};
use crate::modules::{self, Switch};
use crate::storage_claims;

pub const FILENAME_MAX_CHARS: usize = 255;
pub const UPLOAD_KEY_MAX_CHARS: usize = 64;
pub const ATTACHMENTS_PER_NOTE_MAX: u64 = 100;
pub const INLINE_MAX_BYTES: usize = 1024 * 1024;
pub const INLINE_TEXT_MAX_BYTES: usize = 256 * 1024;
const SNIFF_BYTES: usize = 8 * 1024;
const HASH_CHUNK_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct AttachmentId(i64);

impl AttachmentId {
    pub fn parse(id: i64) -> Option<Self> {
        (id > 0).then_some(Self(id))
    }

    pub const fn get(self) -> i64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameError {
    Empty,
    TooLong,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileName(String);

impl FileName {
    pub fn parse(raw: &str) -> Result<Self, NameError> {
        let leaf = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
        let cleaned: String = leaf
            .nfc()
            .filter(|ch| !ch.is_control() && !is_bidi_control(*ch))
            .collect();
        let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() || collapsed == "." || collapsed == ".." {
            return Err(NameError::Empty);
        }
        if collapsed.chars().count() > FILENAME_MAX_CHARS {
            return Err(NameError::TooLong);
        }
        Ok(Self(collapsed))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadKey(String);

impl UploadKey {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let valid = !trimmed.is_empty()
            && trimmed.len() <= UPLOAD_KEY_MAX_CHARS
            && trimmed
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
        valid.then(|| Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

pub enum Bytes {
    Inline(Vec<u8>),
    Received(UploadedFile),
}

impl Bytes {
    pub fn size_bytes(&self) -> u64 {
        match self {
            Self::Inline(bytes) => u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            Self::Received(file) => file.size(),
        }
    }
}

pub struct Incoming {
    pub name: FileName,
    pub bytes: Bytes,
    pub upload_key: Option<UploadKey>,
    pub check_module_on: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub id: AttachmentId,
    pub note_id: NoteId,
    pub filename: String,
    pub media_type: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub created_at: Timestamp,
    pub added_by: Author,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub info: Info,
    pub space: SpaceRef,
    object_key: String,
}

impl Stored {
    pub fn object_key(&self) -> &str {
        &self.object_key
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removed {
    pub id: AttachmentId,
    pub note_id: NoteId,
    pub filename: String,
    pub space: SpaceRef,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attached {
    New(Info),
    AlreadyAttached(Info),
    NoteMissing,
    TooLarge { max_bytes: u64 },
    NoteFull,
    ModulePaused,
    Expired,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemovedOutcome {
    Done(Removed),
    NotFound,
    ModulePaused,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineContent {
    Text(String),
    Image { base64: String, media_type: String },
    NotInline,
    MissingObject,
}

pub fn max_bytes() -> u64 {
    laravel::config().section::<Notes>().attachment_max_bytes()
}

pub fn effective_inline_max_bytes() -> usize {
    usize::try_from(max_bytes()).map_or(INLINE_MAX_BYTES, |cap| cap.min(INLINE_MAX_BYTES))
}

pub fn submission_hash(user_id: i64, author: Author, note_id: NoteId, key: &UploadKey) -> String {
    let (actor_kind, connection_id) = match author {
        Author::User => (b"user".as_slice(), 0_i64),
        Author::Connection(id) => (b"connection".as_slice(), id),
    };
    let mut hasher = Sha256::new();
    hash_part(&mut hasher, actor_kind);
    hash_part(&mut hasher, &user_id.to_be_bytes());
    hash_part(&mut hasher, &connection_id.to_be_bytes());
    hash_part(&mut hasher, &note_id.get().to_be_bytes());
    hash_part(&mut hasher, key.as_str().as_bytes());
    hex_digest(&hasher.finalize())
}

pub async fn list(within: &Within, note_id: NoteId) -> laravel::Result<Vec<Info>> {
    let rows: Vec<AttachmentRow> = within
        .notes()
        .join(
            "note_attachments",
            col("note_attachments.user_id").eq(col("notes.user_id"))
                & col("note_attachments.note_id").eq(col("notes.id")),
        )
        .join(
            "private_storage_claims",
            col("private_storage_claims.user_id").eq(col("note_attachments.user_id"))
                & col("private_storage_claims.id").eq(col("note_attachments.claim_id")),
        )
        .filter(col("notes.id").eq(note_id.get()) & col("private_storage_claims.expires_at").is_null())
        .select([
            "note_attachments.id",
            "note_attachments.note_id",
            "note_attachments.filename",
            "note_attachments.media_type",
            "note_attachments.size_bytes",
            "note_attachments.sha256",
            "note_attachments.created_by_connection_id",
            "note_attachments.created_at",
        ])
        .order_by(col("note_attachments.created_at").desc())
        .order_by(col("note_attachments.id").desc())
        .limit(ATTACHMENTS_PER_NOTE_MAX)
        .get()
        .await?;

    Ok(rows.into_iter().map(Info::from).collect())
}

pub async fn find(within: &Within, id: AttachmentId) -> laravel::Result<Option<Stored>> {
    let row: Option<StoredRow> = within
        .notes()
        .join(
            "note_attachments",
            col("note_attachments.user_id").eq(col("notes.user_id"))
                & col("note_attachments.note_id").eq(col("notes.id")),
        )
        .join(
            "private_storage_claims",
            col("private_storage_claims.user_id").eq(col("note_attachments.user_id"))
                & col("private_storage_claims.id").eq(col("note_attachments.claim_id")),
        )
        .join(
            "spaces",
            col("spaces.user_id").eq(col("notes.user_id")) & col("spaces.id").eq(col("notes.space_id")),
        )
        .filter(col("note_attachments.id").eq(id.get()) & col("private_storage_claims.expires_at").is_null())
        .select([
            "note_attachments.id",
            "note_attachments.note_id",
            "note_attachments.claim_id",
            "note_attachments.filename",
            "note_attachments.media_type",
            "note_attachments.size_bytes",
            "note_attachments.sha256",
            "note_attachments.created_by_connection_id",
            "note_attachments.created_at",
            "spaces.id AS space_id",
            "spaces.name AS space_name",
        ])
        .first()
        .await?;

    Ok(row.map(Stored::from))
}

pub async fn find_for_note(within: &Within, note_id: NoteId, id: AttachmentId) -> laravel::Result<Option<Stored>> {
    Ok(find(within, id).await?.filter(|stored| stored.info.note_id == note_id))
}

pub async fn attach(place: &InSpace, note_id: NoteId, incoming: Incoming) -> laravel::Result<Attached> {
    let cap = max_bytes();
    let size = incoming.bytes.size_bytes();
    if size > cap {
        return Ok(Attached::TooLarge { max_bytes: cap });
    }
    let size_i64 = i64::try_from(size).map_err(|_| laravel::Error::msg("attachment size exceeds i64"))?;

    let sub_hash = incoming
        .upload_key
        .as_ref()
        .map(|key| submission_hash(place.user_id(), place.author(), note_id, key));

    if let Some(hash) = sub_hash.as_deref()
        && let Some(existing) = existing_by_submission(place, note_id, hash).await?
    {
        return Ok(Attached::AlreadyAttached(existing));
    }

    if !place.note(note_id).use_write_connection().exists().await? {
        return Ok(Attached::NoteMissing);
    }

    let (sha256, media_type) = inspect_bytes(&incoming.bytes, incoming.name.as_str()).await?;
    let claim = storage_claims::reserve(place.user_id()).await?;

    let write_result = match incoming.bytes {
        Bytes::Inline(bytes) => storage::put(claim.object_key(), bytes).await,
        Bytes::Received(file) => file
            .store_as(storage_claims::OBJECT_PREFIX, claim.id())
            .await
            .map(|_| ()),
    };
    if let Err(error) = write_result {
        storage_claims::release(place.user_id(), claim.id()).await;
        return Err(error);
    }

    let publish_result = db::transaction_with_attempts(3, async |_| {
        reserve_sqlite_writer().await?;

        if incoming.check_module_on
            && modules::availability_locked(Owner::Module(KEY)).await? != Availability::Module(Switch::On)
        {
            return Ok(Attached::ModulePaused);
        }

        let exists: Option<i64> = place.note(note_id).lock_for_update().value("id").await?;
        if exists.is_none() {
            return Ok(Attached::NoteMissing);
        }

        if let Some(hash) = sub_hash.as_deref()
            && let Some(existing) = existing_by_submission(place, note_id, hash).await?
        {
            return Ok(Attached::AlreadyAttached(existing));
        }

        let count = db::table("note_attachments")
            .filter(col("user_id").eq(place.user_id()) & col("note_id").eq(note_id.get()))
            .count()
            .await?;
        if count >= ATTACHMENTS_PER_NOTE_MAX {
            return Ok(Attached::NoteFull);
        }

        if !storage_claims::publish(place.user_id(), claim.id()).await? {
            return Ok(Attached::Expired);
        }

        let created_at = laravel::now().timestamp();
        let inserted = db::table("note_attachments")
            .insert_get_id(
                values! {
                    user_id: place.user_id(),
                    note_id: note_id.get(),
                    claim_id: claim.id(),
                    filename: incoming.name.as_str(),
                    media_type: media_type.as_str(),
                    size_bytes: size_i64,
                    sha256: sha256.as_str(),
                    submission_hash: sub_hash.as_deref(),
                    created_by_connection_id: place.author().connection_id(),
                    created_at: created_at,
                },
                "id",
            )
            .await;

        match inserted {
            Ok(id) => Ok(Attached::New(Info {
                id: AttachmentId(id),
                note_id,
                filename: incoming.name.as_str().to_owned(),
                media_type: media_type.clone(),
                size_bytes: size_i64,
                sha256: sha256.clone(),
                created_at,
                added_by: place.author(),
            })),
            Err(error) if sub_hash.is_some() && is_unique_violation(&error) => {
                if let Some(hash) = sub_hash.as_deref()
                    && let Some(existing) = existing_by_submission(place, note_id, hash).await?
                {
                    return Ok(Attached::AlreadyAttached(existing));
                }
                Err(error)
            }
            Err(error) => Err(error),
        }
    })
    .await;

    match publish_result {
        Ok(Attached::New(info)) => {
            events::publish(NotesUpdated {
                user_id: place.user_id(),
            })
            .await;
            Ok(Attached::New(info))
        }
        Ok(other) => {
            storage_claims::release(place.user_id(), claim.id()).await;
            Ok(other)
        }
        Err(error) => {
            storage_claims::release(place.user_id(), claim.id()).await;
            Err(error)
        }
    }
}

pub async fn remove(
    place: &InSpace,
    id: AttachmentId,
    expected_note: Option<NoteId>,
    check_module_on: bool,
) -> laravel::Result<RemovedOutcome> {
    let outcome = db::transaction_with_attempts(3, async |_| {
        reserve_sqlite_writer().await?;

        if check_module_on
            && modules::availability_locked(Owner::Module(KEY)).await? != Availability::Module(Switch::On)
        {
            return Ok((RemovedOutcome::ModulePaused, None));
        }

        let row: Option<RemoveRow> = db::table("note_attachments")
            .join(
                "notes",
                col("notes.user_id").eq(col("note_attachments.user_id"))
                    & col("notes.id").eq(col("note_attachments.note_id")),
            )
            .filter(
                col("note_attachments.user_id").eq(place.user_id())
                    & col("note_attachments.id").eq(id.get())
                    & col("notes.space_id").eq(place.space().id),
            )
            .when_some(expected_note, |query, note_id| {
                query.filter(col("note_attachments.note_id").eq(note_id.get()))
            })
            .select([
                "note_attachments.id",
                "note_attachments.note_id",
                "note_attachments.claim_id",
                "note_attachments.filename",
            ])
            .first()
            .await?;

        let Some(row) = row else {
            return Ok((RemovedOutcome::NotFound, None));
        };

        let note_id = NoteId::parse(row.note_id).expect("stored note id is positive");
        let locked: Option<i64> = place.note(note_id).lock_for_update().value("id").await?;
        if locked.is_none() {
            return Ok((RemovedOutcome::NotFound, None));
        }

        let deleted = db::table("note_attachments")
            .filter(col("user_id").eq(place.user_id()) & col("note_id").eq(note_id.get()) & col("id").eq(id.get()))
            .delete()
            .await?;
        if deleted == 0 {
            return Ok((RemovedOutcome::NotFound, None));
        }

        Ok((
            RemovedOutcome::Done(Removed {
                id,
                note_id,
                filename: row.filename,
                space: place.space().clone(),
            }),
            Some(storage_claims::object_key(&row.claim_id)),
        ))
    })
    .await?;

    if let Some(key) = outcome.1 {
        storage_claims::delete_objects(&[key]).await;
        events::publish(NotesUpdated {
            user_id: place.user_id(),
        })
        .await;
    }

    Ok(outcome.0)
}

pub fn download(stored: &Stored) -> laravel::Result<Response> {
    let file = storage::download(&stored.object_key)?
        .name(&stored.info.filename)
        .content_type("application/octet-stream");
    Ok(file
        .into_response()
        .with_header("cache-control", "private, no-store")
        .with_header("referrer-policy", "no-referrer"))
}

pub async fn object_size(stored: &Stored) -> laravel::Result<Option<u64>> {
    match storage::metadata(&stored.object_key).await {
        Ok(metadata) => Ok(Some(metadata.size)),
        Err(error) if error.is::<storage::NotFound>() => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn is_range_satisfiable(range: &str, size: u64) -> bool {
    let Some(value) = range.strip_prefix("bytes=") else {
        return true;
    };
    if value.contains(',') {
        return true;
    }
    let Some((start, end)) = value.split_once('-') else {
        return true;
    };
    if size == 0 {
        return false;
    }
    if start.is_empty() {
        return end.parse::<u64>().is_ok_and(|length| length > 0);
    }
    let Ok(start) = start.parse::<u64>() else {
        return false;
    };
    let end = if end.is_empty() {
        size - 1
    } else {
        let Ok(parsed) = end.parse::<u64>() else {
            return false;
        };
        parsed.min(size - 1)
    };
    start < size && start <= end
}

pub async fn read_inline(stored: &Stored) -> laravel::Result<InlineContent> {
    let size = usize::try_from(stored.info.size_bytes).unwrap_or(usize::MAX);
    if is_inline_image(&stored.info.media_type) && size <= effective_inline_max_bytes() {
        let bytes = match storage::get_with_limit(&stored.object_key, INLINE_MAX_BYTES as u64).await {
            Ok(bytes) => bytes,
            Err(error) if error.is::<storage::NotFound>() => return Ok(InlineContent::MissingObject),
            Err(error) => return Err(error),
        };
        let detected = infer::get(&bytes).map(|kind| kind.mime_type());
        let Some(mime) = detected.filter(|mime| is_inline_image(mime)) else {
            return Ok(InlineContent::NotInline);
        };
        return Ok(InlineContent::Image {
            base64: STANDARD.encode(&bytes),
            media_type: mime.to_owned(),
        });
    }

    if is_inline_text(&stored.info.media_type) && size <= INLINE_TEXT_MAX_BYTES {
        let bytes = match storage::get_with_limit(&stored.object_key, INLINE_TEXT_MAX_BYTES as u64).await {
            Ok(bytes) => bytes,
            Err(error) if error.is::<storage::NotFound>() => return Ok(InlineContent::MissingObject),
            Err(error) => return Err(error),
        };
        if bytes.contains(&0) {
            return Ok(InlineContent::NotInline);
        }
        let Ok(text) = String::from_utf8(bytes.to_vec()) else {
            return Ok(InlineContent::NotInline);
        };
        return Ok(InlineContent::Text(text));
    }

    Ok(InlineContent::NotInline)
}

fn is_inline_image(media_type: &str) -> bool {
    matches!(media_type, "image/png" | "image/jpeg" | "image/gif" | "image/webp")
}

fn is_inline_text(media_type: &str) -> bool {
    let base = media_type.split(';').next().unwrap_or(media_type).trim();
    base.starts_with("text/") || base == "application/json"
}

pub async fn find_owner_upload(user_id: i64, note_id: NoteId, key: &UploadKey) -> laravel::Result<Option<String>> {
    let hash = submission_hash(user_id, Author::User, note_id, key);
    db::table("note_attachments")
        .use_write_connection()
        .join(
            "private_storage_claims",
            col("private_storage_claims.user_id").eq(col("note_attachments.user_id"))
                & col("private_storage_claims.id").eq(col("note_attachments.claim_id")),
        )
        .filter(
            col("note_attachments.user_id").eq(user_id)
                & col("note_attachments.note_id").eq(note_id.get())
                & col("note_attachments.submission_hash").eq(hash.as_str())
                & col("private_storage_claims.expires_at").is_null(),
        )
        .value("note_attachments.filename")
        .await
}

async fn existing_by_submission(place: &InSpace, note_id: NoteId, hash: &str) -> laravel::Result<Option<Info>> {
    let row: Option<AttachmentRow> = db::table("note_attachments")
        .use_write_connection()
        .join(
            "notes",
            col("notes.user_id").eq(col("note_attachments.user_id"))
                & col("notes.id").eq(col("note_attachments.note_id")),
        )
        .join(
            "private_storage_claims",
            col("private_storage_claims.user_id").eq(col("note_attachments.user_id"))
                & col("private_storage_claims.id").eq(col("note_attachments.claim_id")),
        )
        .filter(
            col("note_attachments.user_id").eq(place.user_id())
                & col("note_attachments.note_id").eq(note_id.get())
                & col("notes.space_id").eq(place.space().id)
                & col("note_attachments.submission_hash").eq(hash)
                & col("private_storage_claims.expires_at").is_null(),
        )
        .select([
            "note_attachments.id",
            "note_attachments.note_id",
            "note_attachments.filename",
            "note_attachments.media_type",
            "note_attachments.size_bytes",
            "note_attachments.sha256",
            "note_attachments.created_by_connection_id",
            "note_attachments.created_at",
        ])
        .first()
        .await?;

    Ok(row.map(Info::from))
}

async fn inspect_bytes(bytes: &Bytes, filename: &str) -> laravel::Result<(String, String)> {
    match bytes {
        Bytes::Inline(data) => {
            let mut hasher = Sha256::new();
            hasher.update(data);
            let digest = hex_digest(&hasher.finalize());
            let head = &data[..data.len().min(SNIFF_BYTES)];
            let media_type = sniff_media_type(head, data.len() <= SNIFF_BYTES, filename);
            Ok((digest, media_type))
        }
        Bytes::Received(file) => {
            let mut reader = tokio::fs::File::open(file.path()).await?;
            let mut hasher = Sha256::new();
            let mut sample = Vec::with_capacity(SNIFF_BYTES);
            let mut buffer = vec![0_u8; HASH_CHUNK_BYTES];
            let mut total = 0_usize;
            loop {
                let read = reader.read(&mut buffer).await?;
                if read == 0 {
                    break;
                }
                let slice = &buffer[..read];
                hasher.update(slice);
                if sample.len() < SNIFF_BYTES {
                    let take = (SNIFF_BYTES - sample.len()).min(read);
                    sample.extend_from_slice(&slice[..take]);
                }
                total = total.saturating_add(read);
            }
            let digest = hex_digest(&hasher.finalize());
            let media_type = sniff_media_type(&sample, total <= SNIFF_BYTES, filename);
            Ok((digest, media_type))
        }
    }
}

fn sniff_media_type(sample: &[u8], whole_file: bool, filename: &str) -> String {
    if let Some(kind) = infer::get(sample) {
        return kind.mime_type().to_owned();
    }
    if sample.is_empty() || (!sample.contains(&0) && is_utf8_prefix(sample, whole_file)) {
        return text_media_type(filename).to_owned();
    }
    "application/octet-stream".to_owned()
}

fn is_utf8_prefix(sample: &[u8], whole_file: bool) -> bool {
    match std::str::from_utf8(sample) {
        Ok(_) => true,
        Err(error) => !whole_file && error.error_len().is_none(),
    }
}

fn text_media_type(filename: &str) -> &'static str {
    let ext = filename.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase());
    match ext.as_deref() {
        Some("md" | "markdown") => "text/markdown; charset=utf-8",
        Some("csv") => "text/csv; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        _ => "text/plain; charset=utf-8",
    }
}

fn hash_part(hasher: &mut Sha256, bytes: &[u8]) {
    let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    hasher.update(len.to_be_bytes());
    hasher.update(bytes);
}

fn hex_digest(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn is_unique_violation(error: &laravel::Error) -> bool {
    let text = error.to_string().to_ascii_lowercase();
    text.contains("unique constraint") || text.contains("duplicate key") || text.contains("23505")
}

#[derive(db::FromRow)]
struct AttachmentRow {
    id: i64,
    note_id: i64,
    filename: String,
    media_type: String,
    size_bytes: i64,
    sha256: String,
    created_by_connection_id: Option<i64>,
    created_at: Timestamp,
}

impl From<AttachmentRow> for Info {
    fn from(row: AttachmentRow) -> Self {
        Self {
            id: AttachmentId(row.id),
            note_id: NoteId::parse(row.note_id).expect("stored note id is positive"),
            filename: row.filename,
            media_type: row.media_type,
            size_bytes: row.size_bytes,
            sha256: row.sha256,
            created_at: row.created_at,
            added_by: Author::of(row.created_by_connection_id),
        }
    }
}

#[derive(db::FromRow)]
struct StoredRow {
    id: i64,
    note_id: i64,
    claim_id: String,
    filename: String,
    media_type: String,
    size_bytes: i64,
    sha256: String,
    created_by_connection_id: Option<i64>,
    created_at: Timestamp,
    space_id: i64,
    space_name: String,
}

impl From<StoredRow> for Stored {
    fn from(row: StoredRow) -> Self {
        Self {
            info: Info {
                id: AttachmentId(row.id),
                note_id: NoteId::parse(row.note_id).expect("stored note id is positive"),
                filename: row.filename,
                media_type: row.media_type,
                size_bytes: row.size_bytes,
                sha256: row.sha256,
                created_at: row.created_at,
                added_by: Author::of(row.created_by_connection_id),
            },
            space: SpaceRef {
                id: row.space_id,
                name: row.space_name,
            },
            object_key: storage_claims::object_key(&row.claim_id),
        }
    }
}

#[derive(db::FromRow)]
struct RemoveRow {
    #[allow(dead_code)]
    id: i64,
    note_id: i64,
    claim_id: String,
    filename: String,
}
