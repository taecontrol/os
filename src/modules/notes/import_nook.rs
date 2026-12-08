use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use laravel::console::{Console, clap};
use laravel::db::{self, col, values};
use laravel::storage;
use laravel::time::Timestamp;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use unicode_normalization::UnicodeNormalization;

use super::KEY;
use super::attachments::{
    self, ATTACHMENTS_PER_NOTE_MAX, FileName, HASH_CHUNK_BYTES, SNIFF_BYTES, hex_digest, is_unique_violation,
    sniff_media_type,
};
use super::store::NoteId;
use super::text::{self, Body, TITLE_MAX_CHARS, Tag, Tags, Title};
use crate::capabilities::Owner;
use crate::config::database::reserve_sqlite_writer;
use crate::gate::Availability;
use crate::models::User;
use crate::modules::{self, Switch};
use crate::spaces::{self, SpaceName};
use crate::storage_claims;

const MANIFEST_VERSION: u32 = 1;
const SUBMISSION_KEY_PREFIX: &str = "nook:";
const SUBMISSION_KEY_MAX_LEN: usize = 64;

#[derive(clap::Parser)]
#[command(
    name = "notes:import-nook",
    about = "Import notes and attachments exported from Nook for one user"
)]
pub struct ImportNook {
    #[arg(help = "Export directory containing manifest.json and files/")]
    dir: PathBuf,
    #[arg(long, help = "Email address of the OS user who will own the imported notes")]
    user: String,
    #[arg(long, help = "Path to the bucket-to-space mapping JSON file")]
    map: PathBuf,
    #[arg(long, help = "Validate and print what would be imported without writing anything")]
    dry_run: bool,
}

#[laravel::console::command]
impl ImportNook {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        let options = Options {
            dir: self.dir,
            user_email: self.user,
            map_path: self.map,
            dry_run: self.dry_run,
        };

        match run(&options).await {
            Ok(summary) => {
                if options.dry_run {
                    console.info(format!(
                        "Dry run complete: {} spaces to create ({} existing), {} notes to import ({} existing, {} skipped by map), {} attachments to upload ({} existing).",
                        summary.spaces_created,
                        summary.spaces_existing,
                        summary.notes_imported,
                        summary.notes_existing,
                        summary.notes_skipped_by_map,
                        summary.attachments_imported,
                        summary.attachments_existing,
                    ));
                } else {
                    console.success(format!(
                        "Imported {} notes ({} existing, {} skipped by map) and {} attachments ({} existing) into {} spaces ({} created, {} existing).",
                        summary.notes_imported,
                        summary.notes_existing,
                        summary.notes_skipped_by_map,
                        summary.attachments_imported,
                        summary.attachments_existing,
                        summary.spaces_created + summary.spaces_existing,
                        summary.spaces_created,
                        summary.spaces_existing,
                    ));
                    if summary.notes_imported > 0 {
                        console.info("Run `os notes:embed-stale` to index imported notes for meaning search.");
                    }
                }
                Ok(0)
            }
            Err(ImportError::Validation(message)) => {
                console.error(message);
                Ok(1)
            }
            Err(ImportError::System(error)) => Err(error),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub dir: PathBuf,
    pub user_email: String,
    pub map_path: PathBuf,
    pub dry_run: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub spaces_created: u64,
    pub spaces_existing: u64,
    pub notes_imported: u64,
    pub notes_existing: u64,
    pub notes_skipped_by_map: u64,
    pub attachments_imported: u64,
    pub attachments_existing: u64,
}

#[derive(Debug)]
pub enum ImportError {
    Validation(String),
    System(laravel::Error),
}

impl From<laravel::Error> for ImportError {
    fn from(error: laravel::Error) -> Self {
        Self::System(error)
    }
}

pub async fn run(options: &Options) -> Result<Summary, ImportError> {
    storage_claims::verify_private_disk(&laravel::config()).map_err(ImportError::Validation)?;

    if !modules::is_on(KEY).await {
        return Err(ImportError::Validation(
            "Notes is turned off. Run `os module:on notes` before importing.".to_owned(),
        ));
    }

    let email = options.user_email.trim().to_lowercase();
    if email.is_empty() {
        return Err(ImportError::Validation("Pass a non-empty --user email.".to_owned()));
    }
    let Some(user) = User::query()
        .use_write_connection()
        .filter(User::email.eq(email.as_str()))
        .first()
        .await?
    else {
        return Err(ImportError::Validation(format!("No user has `{email}`.")));
    };

    let plan = prepare_plan(&options.dir, &options.map_path).await?;
    let preflight_summary = verify_existing_state(user.id, &plan).await?;

    if options.dry_run {
        return Ok(preflight_summary);
    }

    let mut summary = Summary {
        notes_skipped_by_map: plan.skipped_by_map,
        ..Summary::default()
    };

    let mut seen_spaces: HashSet<String> = HashSet::new();
    for note in &plan.notes {
        let written = upsert_note(user.id, note).await?;
        if seen_spaces.insert(note.space.key().to_owned()) {
            if written.space_created {
                summary.spaces_created += 1;
            } else {
                summary.spaces_existing += 1;
            }
        }
        if written.note_created {
            summary.notes_imported += 1;
        } else {
            summary.notes_existing += 1;
        }

        for attachment in &note.attachments {
            let uploaded = import_attachment(user.id, written.note_id, &note.source_id, &plan, attachment).await?;
            if uploaded {
                summary.attachments_imported += 1;
            } else {
                summary.attachments_existing += 1;
            }
        }
    }

    Ok(summary)
}

#[derive(db::FromRow)]
struct ExistingNote {
    id: i64,
    space_name: String,
    space_name_key: String,
}

#[derive(db::FromRow)]
struct ExistingAttachment {
    size_bytes: i64,
    sha256: String,
}

async fn verify_existing_state(user_id: i64, plan: &Plan) -> Result<Summary, ImportError> {
    let mut summary = Summary {
        notes_skipped_by_map: plan.skipped_by_map,
        ..Summary::default()
    };

    for space_name in &plan.spaces {
        if spaces::named(user_id, space_name).await?.is_some() {
            summary.spaces_existing += 1;
        } else {
            summary.spaces_created += 1;
        }
    }

    for note in &plan.notes {
        let existing_note = find_note_by_submission_key(user_id, &note.submission_key).await?;
        match existing_note {
            Some(existing) => {
                if existing.space_name_key != note.space.key() {
                    return Err(ImportError::Validation(format!(
                        "Memory `{}` is already imported in Space `{}`, which differs from mapped Space `{}`.",
                        note.source_id,
                        existing.space_name,
                        note.space.as_str()
                    )));
                }
                let note_id =
                    NoteId::parse(existing.id).ok_or_else(|| laravel::Error::msg("Stored note id not positive"))?;
                summary.notes_existing += 1;

                let existing_count = db::table("note_attachments")
                    .use_write_connection()
                    .filter(col("user_id").eq(user_id) & col("note_id").eq(note_id.get()))
                    .count()
                    .await?;
                let mut new_for_note = 0_u64;
                for attachment in &note.attachments {
                    let sub_hash =
                        attachment_submission_hash(user_id, note_id, &note.source_id, attachment.name.as_str());
                    match find_existing_attachment(user_id, note_id, &sub_hash).await? {
                        Some(stored) => {
                            verify_matching_existing_attachment(&stored, &note.source_id, attachment)?;
                            summary.attachments_existing += 1;
                        }
                        None => {
                            new_for_note += 1;
                            summary.attachments_imported += 1;
                        }
                    }
                }
                if existing_count.saturating_add(new_for_note) > ATTACHMENTS_PER_NOTE_MAX {
                    return Err(ImportError::Validation(format!(
                        "Note `{}` would exceed {ATTACHMENTS_PER_NOTE_MAX} attachments.",
                        note.source_id
                    )));
                }
            }
            None => {
                summary.notes_imported += 1;
                summary.attachments_imported += u64::try_from(note.attachments.len()).unwrap_or(0);
            }
        }
    }

    Ok(summary)
}

fn verify_matching_existing_attachment(
    stored: &ExistingAttachment,
    source_id: &str,
    attachment: &PreparedAttachment,
) -> Result<(), ImportError> {
    let expected_size = i64::try_from(attachment.size)
        .map_err(|_| ImportError::Validation("Attachment size exceeds i64.".to_owned()))?;
    if stored.size_bytes != expected_size || stored.sha256 != attachment.sha256 {
        return Err(ImportError::Validation(format!(
            "Attachment `{}` on memory `{source_id}` is already imported with different content.",
            attachment.name.as_str()
        )));
    }
    Ok(())
}

async fn find_note_by_submission_key(user_id: i64, submission_key: &str) -> laravel::Result<Option<ExistingNote>> {
    db::table("notes")
        .use_write_connection()
        .join(
            "spaces",
            col("spaces.user_id").eq(col("notes.user_id")) & col("spaces.id").eq(col("notes.space_id")),
        )
        .filter(col("notes.user_id").eq(user_id) & col("notes.submission_key").eq(submission_key))
        .select([
            "notes.id",
            "spaces.name AS space_name",
            "spaces.name_key AS space_name_key",
        ])
        .first()
        .await
}

struct UpsertedNote {
    note_id: NoteId,
    note_created: bool,
    space_created: bool,
}

async fn upsert_note(user_id: i64, note: &PreparedNote) -> Result<UpsertedNote, ImportError> {
    if let Some(existing) = find_note_by_submission_key(user_id, &note.submission_key).await? {
        return Ok(UpsertedNote {
            note_id: ensure_existing_note_space(&existing, note)?,
            note_created: false,
            space_created: false,
        });
    }

    let search_key = text::search_key(note.title.as_str(), note.body.as_str());
    let attempt = db::transaction_with_attempts(3, async |_| {
        reserve_sqlite_writer().await?;

        if modules::availability_locked(Owner::Module(KEY)).await? != Availability::Module(Switch::On) {
            return Ok(NoteWrite::ModulePaused);
        }

        if let Some(existing) = find_note_by_submission_key(user_id, &note.submission_key).await? {
            return Ok(NoteWrite::Existing(existing));
        }

        let (space_id, space_created) = match spaces::named(user_id, &note.space).await? {
            Some(existing) => (existing.id, false),
            None => {
                let now = laravel::now().timestamp();
                let inserted = db::table("spaces")
                    .insert_or_ignore(values! {
                        user_id: user_id,
                        name: note.space.as_str(),
                        name_key: note.space.key(),
                        created_at: now,
                        updated_at: now,
                    })
                    .await?;
                let space = spaces::named(user_id, &note.space)
                    .await?
                    .ok_or_else(|| laravel::Error::msg("A new Space vanished right after it was saved."))?;
                (space.id, inserted == 1)
            }
        };

        let id = db::table("notes")
            .insert_get_id(
                values! {
                    user_id: user_id,
                    space_id: space_id,
                    title: note.title.as_str(),
                    body: note.body.as_str(),
                    search_key: search_key.as_str(),
                    version: 1_i64,
                    submission_key: Some(note.submission_key.as_str()),
                    created_by_connection_id: Option::<i64>::None,
                    edited_by_connection_id: Option::<i64>::None,
                    created_at: note.created_at,
                    updated_at: note.updated_at,
                },
                "id",
            )
            .await?;

        let note_id = NoteId::parse(id).ok_or_else(|| laravel::Error::msg("Inserted note id not positive"))?;
        for tag in note.tags.as_slice() {
            db::table("note_tags")
                .insert(values! {
                    user_id: user_id,
                    note_id: note_id.get(),
                    tag: tag.as_str(),
                })
                .await?;
        }
        Ok(NoteWrite::Created { note_id, space_created })
    })
    .await;

    match attempt {
        Ok(NoteWrite::Created { note_id, space_created }) => Ok(UpsertedNote {
            note_id,
            note_created: true,
            space_created,
        }),
        Ok(NoteWrite::Existing(existing)) => Ok(UpsertedNote {
            note_id: ensure_existing_note_space(&existing, note)?,
            note_created: false,
            space_created: false,
        }),
        Ok(NoteWrite::ModulePaused) => Err(ImportError::Validation(
            "Notes is turned off. Run `os module:on notes` before importing.".to_owned(),
        )),
        Err(error) if is_unique_violation(&error) => {
            if let Some(existing) = find_note_by_submission_key(user_id, &note.submission_key).await? {
                return Ok(UpsertedNote {
                    note_id: ensure_existing_note_space(&existing, note)?,
                    note_created: false,
                    space_created: false,
                });
            }
            Err(ImportError::System(error))
        }
        Err(error) => Err(ImportError::System(error)),
    }
}

enum NoteWrite {
    Created { note_id: NoteId, space_created: bool },
    Existing(ExistingNote),
    ModulePaused,
}

fn ensure_existing_note_space(existing: &ExistingNote, note: &PreparedNote) -> Result<NoteId, ImportError> {
    if existing.space_name_key != note.space.key() {
        return Err(ImportError::Validation(format!(
            "Memory `{}` is already imported in Space `{}`, which differs from mapped Space `{}`.",
            note.source_id,
            existing.space_name,
            note.space.as_str()
        )));
    }
    NoteId::parse(existing.id).ok_or_else(|| ImportError::System(laravel::Error::msg("Stored note id not positive")))
}

async fn find_existing_attachment(
    user_id: i64,
    note_id: NoteId,
    submission_hash: &str,
) -> laravel::Result<Option<ExistingAttachment>> {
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
                & col("note_attachments.submission_hash").eq(submission_hash)
                & col("private_storage_claims.expires_at").is_null(),
        )
        .select(["note_attachments.size_bytes", "note_attachments.sha256"])
        .first()
        .await
}

async fn import_attachment(
    user_id: i64,
    note_id: NoteId,
    source_id: &str,
    plan: &Plan,
    attachment: &PreparedAttachment,
) -> Result<bool, ImportError> {
    let sub_hash = attachment_submission_hash(user_id, note_id, source_id, attachment.name.as_str());
    if let Some(stored) = find_existing_attachment(user_id, note_id, &sub_hash).await? {
        verify_matching_existing_attachment(&stored, source_id, attachment)?;
        return Ok(false);
    }

    let files_root = plan
        .canonical_files_dir
        .as_deref()
        .ok_or_else(|| ImportError::System(laravel::Error::msg("Files root missing for attachment import")))?;
    let verified_path = resolve_safe_file_path(
        &plan.canonical_export_dir,
        files_root,
        &attachment.relative_path,
        source_id,
    )
    .await?;

    let bytes = tokio::fs::read(&verified_path).await.map_err(|error| {
        ImportError::Validation(format!(
            "Could not read `{}` for memory `{source_id}`: {error}",
            attachment.relative_path
        ))
    })?;
    let actual_size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if actual_size != attachment.size {
        return Err(ImportError::Validation(format!(
            "Attachment `{}` on memory `{source_id}` changed size during import.",
            attachment.name.as_str()
        )));
    }
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let actual_sha = hex_digest(&hasher.finalize());
    if actual_sha != attachment.sha256 {
        return Err(ImportError::Validation(format!(
            "Attachment `{}` on memory `{source_id}` failed SHA-256 verification during import.",
            attachment.name.as_str()
        )));
    }

    let head = &bytes[..bytes.len().min(SNIFF_BYTES)];
    let media_type = sniff_media_type(head, bytes.len() <= SNIFF_BYTES, attachment.name.as_str());
    let size_i64 = i64::try_from(attachment.size)
        .map_err(|_| ImportError::Validation("Attachment size exceeds i64.".to_owned()))?;

    let claim = storage_claims::reserve(user_id).await?;
    if let Err(error) = storage::put(claim.object_key(), bytes).await {
        storage_claims::release(user_id, claim.id()).await;
        return Err(ImportError::System(error));
    }

    let published = db::transaction_with_attempts(3, async |_| {
        reserve_sqlite_writer().await?;

        if modules::availability_locked(Owner::Module(KEY)).await? != Availability::Module(Switch::On) {
            return Ok(PublishState::ModulePaused);
        }

        let exists: Option<i64> = db::table("notes")
            .use_write_connection()
            .filter(col("user_id").eq(user_id) & col("id").eq(note_id.get()))
            .lock_for_update()
            .value("id")
            .await?;
        if exists.is_none() {
            return Ok(PublishState::NoteMissing);
        }

        if let Some(stored) = find_existing_attachment(user_id, note_id, &sub_hash).await? {
            return Ok(PublishState::AlreadyAttached(stored));
        }

        let count = db::table("note_attachments")
            .filter(col("user_id").eq(user_id) & col("note_id").eq(note_id.get()))
            .count()
            .await?;
        if count >= ATTACHMENTS_PER_NOTE_MAX {
            return Ok(PublishState::NoteFull);
        }

        if !storage_claims::publish(user_id, claim.id()).await? {
            return Ok(PublishState::Expired);
        }

        db::table("note_attachments")
            .insert_get_id(
                values! {
                    user_id: user_id,
                    note_id: note_id.get(),
                    claim_id: claim.id(),
                    filename: attachment.name.as_str(),
                    media_type: media_type.as_str(),
                    size_bytes: size_i64,
                    sha256: attachment.sha256.as_str(),
                    submission_hash: Some(sub_hash.as_str()),
                    created_by_connection_id: Option::<i64>::None,
                    created_at: attachment.attached_at,
                },
                "id",
            )
            .await?;

        Ok(PublishState::Created)
    })
    .await;

    match published {
        Ok(PublishState::Created) => Ok(true),
        Ok(PublishState::AlreadyAttached(stored)) => {
            storage_claims::release(user_id, claim.id()).await;
            verify_matching_existing_attachment(&stored, source_id, attachment)?;
            Ok(false)
        }
        Ok(PublishState::ModulePaused) => {
            storage_claims::release(user_id, claim.id()).await;
            Err(ImportError::Validation(
                "Notes is turned off. Run `os module:on notes` before importing.".to_owned(),
            ))
        }
        Ok(PublishState::NoteFull) => {
            storage_claims::release(user_id, claim.id()).await;
            Err(ImportError::Validation(format!(
                "Note `{source_id}` already has {ATTACHMENTS_PER_NOTE_MAX} attachments."
            )))
        }
        Ok(PublishState::NoteMissing) => {
            storage_claims::release(user_id, claim.id()).await;
            Err(ImportError::System(laravel::Error::msg(
                "Target note vanished while attaching imported file",
            )))
        }
        Ok(PublishState::Expired) => {
            storage_claims::release(user_id, claim.id()).await;
            Err(ImportError::System(laravel::Error::msg(
                "Storage claim expired before publishing imported attachment",
            )))
        }
        Err(error) if is_unique_violation(&error) => {
            storage_claims::release(user_id, claim.id()).await;
            if let Some(stored) = find_existing_attachment(user_id, note_id, &sub_hash).await? {
                verify_matching_existing_attachment(&stored, source_id, attachment)?;
                return Ok(false);
            }
            Err(ImportError::System(error))
        }
        Err(error) => {
            storage_claims::release(user_id, claim.id()).await;
            Err(ImportError::System(error))
        }
    }
}

enum PublishState {
    Created,
    AlreadyAttached(ExistingAttachment),
    ModulePaused,
    NoteFull,
    NoteMissing,
    Expired,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    #[allow(dead_code)]
    exported_at: String,
    #[serde(default)]
    #[allow(dead_code)]
    buckets: Vec<ManifestBucket>,
    memories: Vec<ManifestMemory>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestBucket {
    #[allow(dead_code)]
    path: String,
    #[allow(dead_code)]
    created_at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestMemory {
    id: String,
    bucket: String,
    content: String,
    #[serde(default)]
    tags: Vec<String>,
    created_at: String,
    updated_at: String,
    #[serde(default)]
    files: Vec<ManifestFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestFile {
    name: String,
    #[allow(dead_code)]
    media_type: String,
    size: u64,
    sha256: String,
    attached_at: String,
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    buckets: BTreeMap<String, BucketMapping>,
    #[serde(default)]
    skip_buckets: Vec<String>,
    #[serde(default)]
    skip_ids: Vec<String>,
    #[serde(default)]
    drop_tags: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BucketMapping {
    space: String,
    #[serde(default)]
    tags: Vec<String>,
}

struct Plan {
    canonical_export_dir: PathBuf,
    canonical_files_dir: Option<PathBuf>,
    spaces: Vec<SpaceName>,
    notes: Vec<PreparedNote>,
    skipped_by_map: u64,
}

struct PreparedNote {
    source_id: String,
    submission_key: String,
    space: SpaceName,
    title: Title,
    body: Body,
    tags: Tags,
    created_at: Timestamp,
    updated_at: Timestamp,
    attachments: Vec<PreparedAttachment>,
}

struct PreparedAttachment {
    name: FileName,
    size: u64,
    sha256: String,
    attached_at: Timestamp,
    relative_path: String,
}

async fn prepare_plan(dir: &Path, map_path: &Path) -> Result<Plan, ImportError> {
    let dir_meta = tokio::fs::symlink_metadata(dir).await.map_err(|error| {
        ImportError::Validation(format!(
            "Could not inspect export directory `{}`: {error}",
            dir.display()
        ))
    })?;
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return Err(ImportError::Validation(format!(
            "Export directory `{}` must be a real directory, not a symbolic link.",
            dir.display()
        )));
    }
    let canonical_export_dir = tokio::fs::canonicalize(dir).await.map_err(|error| {
        ImportError::Validation(format!(
            "Could not resolve export directory `{}`: {error}",
            dir.display()
        ))
    })?;

    let manifest_path = canonical_export_dir.join("manifest.json");
    let manifest_meta = tokio::fs::symlink_metadata(&manifest_path)
        .await
        .map_err(|error| ImportError::Validation(format!("Could not read `{}`: {error}", manifest_path.display())))?;
    if manifest_meta.file_type().is_symlink() || !manifest_meta.is_file() {
        return Err(ImportError::Validation(format!(
            "`{}` must be a regular file.",
            manifest_path.display()
        )));
    }
    let manifest_raw = tokio::fs::read_to_string(&manifest_path)
        .await
        .map_err(|error| ImportError::Validation(format!("Could not read `{}`: {error}", manifest_path.display())))?;
    let manifest: Manifest = serde_json::from_str(&manifest_raw)
        .map_err(|error| ImportError::Validation(format!("Invalid manifest.json: {error}")))?;
    if manifest.version != MANIFEST_VERSION {
        return Err(ImportError::Validation(format!(
            "Unsupported manifest version `{}`; expected `{MANIFEST_VERSION}`.",
            manifest.version
        )));
    }

    let map_raw = tokio::fs::read_to_string(map_path)
        .await
        .map_err(|error| ImportError::Validation(format!("Could not read `{}`: {error}", map_path.display())))?;
    let mapping: Mapping = serde_json::from_str(&map_raw)
        .map_err(|error| ImportError::Validation(format!("Invalid mapping JSON: {error}")))?;

    let skip_buckets: HashSet<&str> = mapping.skip_buckets.iter().map(String::as_str).collect();
    let skip_ids: HashSet<&str> = mapping.skip_ids.iter().map(String::as_str).collect();
    let drop_tags: HashSet<String> = mapping
        .drop_tags
        .iter()
        .map(|tag| tag.trim().nfc().collect::<String>().to_lowercase().nfc().collect())
        .collect();

    for bucket in mapping.buckets.keys() {
        if skip_buckets.contains(bucket.as_str()) {
            return Err(ImportError::Validation(format!(
                "Bucket `{bucket}` appears in both `buckets` and `skip_buckets`."
            )));
        }
    }

    let mut parsed_buckets: HashMap<&str, (SpaceName, Vec<String>)> = HashMap::new();
    for (bucket, target) in &mapping.buckets {
        let space = SpaceName::parse(&target.space).map_err(|problem| {
            ImportError::Validation(format!(
                "Bucket `{bucket}` has invalid Space `{}`: {}",
                target.space,
                problem.explanation()
            ))
        })?;
        let mut extra_tags = Vec::new();
        let mut seen_extra = HashSet::new();
        for raw_tag in &target.tags {
            let parsed = Tag::parse(raw_tag).map_err(|problem| {
                ImportError::Validation(format!(
                    "Bucket `{bucket}` has invalid mapping tags: {}",
                    problem.explanation()
                ))
            })?;
            if seen_extra.insert(parsed.as_str().to_owned()) {
                extra_tags.push(parsed.as_str().to_owned());
            }
        }
        let extra = Tags::parse(&extra_tags).map_err(|problem| {
            ImportError::Validation(format!(
                "Bucket `{bucket}` has invalid mapping tags: {}",
                problem.explanation()
            ))
        })?;
        parsed_buckets.insert(bucket.as_str(), (space, extra.names()));
    }

    let max_bytes = attachments::max_bytes();
    let mut seen_ids = HashSet::new();
    let mut seen_space_keys = HashSet::new();
    let mut spaces_ordered = Vec::new();
    let mut notes = Vec::new();
    let mut skipped_by_map = 0_u64;
    let mut canonical_files_dir: Option<PathBuf> = None;

    for memory in manifest.memories {
        if !seen_ids.insert(memory.id.clone()) {
            return Err(ImportError::Validation(format!(
                "Manifest contains duplicate memory ID `{}`.",
                memory.id
            )));
        }

        let submission_key = format!("{SUBMISSION_KEY_PREFIX}{}", memory.id);
        let valid_id = !memory.id.is_empty()
            && submission_key.len() <= SUBMISSION_KEY_MAX_LEN
            && memory
                .id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
        if !valid_id {
            return Err(ImportError::Validation(format!(
                "Memory ID `{}` isn't a valid ASCII identifier within {SUBMISSION_KEY_MAX_LEN} bytes.",
                memory.id
            )));
        }

        if skip_ids.contains(memory.id.as_str()) || skip_buckets.contains(memory.bucket.as_str()) {
            skipped_by_map += 1;
            continue;
        }

        let Some((space, extra_tags)) = parsed_buckets.get(memory.bucket.as_str()) else {
            return Err(ImportError::Validation(format!(
                "Bucket `{}` (memory `{}`) isn't in `buckets` or `skip_buckets`.",
                memory.bucket, memory.id
            )));
        };

        if seen_space_keys.insert(space.key().to_owned()) {
            spaces_ordered.push(space.clone());
        }

        let created_at: Timestamp = memory.created_at.parse().map_err(|error| {
            ImportError::Validation(format!(
                "Memory `{}` has invalid created_at `{}`: {error}",
                memory.id, memory.created_at
            ))
        })?;
        let updated_at: Timestamp = memory.updated_at.parse().map_err(|error| {
            ImportError::Validation(format!(
                "Memory `{}` has invalid updated_at `{}`: {error}",
                memory.id, memory.updated_at
            ))
        })?;
        if updated_at < created_at {
            return Err(ImportError::Validation(format!(
                "Memory `{}` has updated_at earlier than created_at.",
                memory.id
            )));
        }

        let (raw_title, raw_body) = extract_title_and_body(&memory.content);
        let title = Title::parse(&raw_title).map_err(|problem| {
            ImportError::Validation(format!(
                "Memory `{}` produced an invalid title: {}",
                memory.id,
                problem.explanation()
            ))
        })?;
        let body = Body::parse(&raw_body).map_err(|problem| {
            ImportError::Validation(format!(
                "Memory `{}` has an invalid body: {}",
                memory.id,
                problem.explanation()
            ))
        })?;

        let mut deduped_tags: Vec<String> = Vec::new();
        let mut seen_tag_names = HashSet::new();
        for raw_tag in memory
            .tags
            .iter()
            .filter(|tag| {
                let normalized: String = tag.trim().nfc().collect::<String>().to_lowercase().nfc().collect();
                !drop_tags.contains(&normalized)
            })
            .chain(extra_tags.iter())
        {
            let parsed = Tag::parse(raw_tag).map_err(|problem| {
                ImportError::Validation(format!(
                    "Memory `{}` has invalid tags: {}",
                    memory.id,
                    problem.explanation()
                ))
            })?;
            if seen_tag_names.insert(parsed.as_str().to_owned()) {
                deduped_tags.push(parsed.as_str().to_owned());
            }
        }
        let tags = Tags::parse(&deduped_tags).map_err(|problem| {
            ImportError::Validation(format!(
                "Memory `{}` has invalid tags: {}",
                memory.id,
                problem.explanation()
            ))
        })?;

        if u64::try_from(memory.files.len()).unwrap_or(u64::MAX) > ATTACHMENTS_PER_NOTE_MAX {
            return Err(ImportError::Validation(format!(
                "Memory `{}` has more than {ATTACHMENTS_PER_NOTE_MAX} attachments.",
                memory.id
            )));
        }

        let mut seen_file_names = HashSet::new();
        let mut prepared_files = Vec::with_capacity(memory.files.len());
        for file in memory.files {
            let name = FileName::parse(&file.name).map_err(|_| {
                ImportError::Validation(format!(
                    "Memory `{}` has invalid attachment filename `{}`.",
                    memory.id, file.name
                ))
            })?;
            if !seen_file_names.insert(name.as_str().to_owned()) {
                return Err(ImportError::Validation(format!(
                    "Memory `{}` lists duplicate attachment `{}`.",
                    memory.id,
                    name.as_str()
                )));
            }
            if file.size > max_bytes {
                return Err(ImportError::Validation(format!(
                    "Attachment `{}` on memory `{}` is {} bytes, above the {} byte limit.",
                    name.as_str(),
                    memory.id,
                    file.size,
                    max_bytes
                )));
            }
            if !is_sha256_hex(&file.sha256) {
                return Err(ImportError::Validation(format!(
                    "Attachment `{}` on memory `{}` has invalid sha256 `{}`.",
                    name.as_str(),
                    memory.id,
                    file.sha256
                )));
            }
            let attached_at: Timestamp = file.attached_at.parse().map_err(|error| {
                ImportError::Validation(format!(
                    "Attachment `{}` on memory `{}` has invalid attached_at `{}`: {error}",
                    name.as_str(),
                    memory.id,
                    file.attached_at
                ))
            })?;

            let files_root = match canonical_files_dir.as_ref() {
                Some(path) => path,
                None => {
                    let raw_files_dir = canonical_export_dir.join("files");
                    let meta = tokio::fs::symlink_metadata(&raw_files_dir).await.map_err(|error| {
                        ImportError::Validation(format!("Could not open `{}`: {error}", raw_files_dir.display()))
                    })?;
                    if meta.file_type().is_symlink() || !meta.is_dir() {
                        return Err(ImportError::Validation(format!(
                            "`{}` must be a real directory inside the export directory.",
                            raw_files_dir.display()
                        )));
                    }
                    let root = tokio::fs::canonicalize(&raw_files_dir).await.map_err(|error| {
                        ImportError::Validation(format!("Could not open `{}`: {error}", raw_files_dir.display()))
                    })?;
                    if !root.starts_with(&canonical_export_dir) {
                        return Err(ImportError::Validation(
                            "`files/` escapes the export directory.".to_owned(),
                        ));
                    }
                    canonical_files_dir.insert(root)
                }
            };

            let disk_path = resolve_safe_file_path(&canonical_export_dir, files_root, &file.path, &memory.id).await?;
            verify_file_on_disk(&disk_path, file.size, &file.sha256, &memory.id, name.as_str()).await?;

            prepared_files.push(PreparedAttachment {
                name,
                size: file.size,
                sha256: file.sha256,
                attached_at,
                relative_path: file.path,
            });
        }

        notes.push(PreparedNote {
            source_id: memory.id,
            submission_key,
            space: space.clone(),
            title,
            body,
            tags,
            created_at,
            updated_at,
            attachments: prepared_files,
        });
    }

    Ok(Plan {
        canonical_export_dir,
        canonical_files_dir,
        spaces: spaces_ordered,
        notes,
        skipped_by_map,
    })
}

async fn resolve_safe_file_path(
    canonical_export_dir: &Path,
    canonical_files_dir: &Path,
    relative: &str,
    memory_id: &str,
) -> Result<PathBuf, ImportError> {
    if relative.is_empty() || relative.contains('\\') || relative.contains('\0') {
        return Err(ImportError::Validation(format!(
            "Memory `{memory_id}` has unsafe attachment path `{relative}`."
        )));
    }
    let rel_path = Path::new(relative);
    let mut components = rel_path.components();
    if components.next() != Some(Component::Normal("files".as_ref())) {
        return Err(ImportError::Validation(format!(
            "Memory `{memory_id}` attachment path `{relative}` must live under `files/`."
        )));
    }
    let mut walk = canonical_export_dir.join("files");
    let mut depth = 0_usize;
    for component in components {
        match component {
            Component::Normal(part) => {
                depth += 1;
                walk.push(part);
                let meta = tokio::fs::symlink_metadata(&walk).await.map_err(|error| {
                    ImportError::Validation(format!(
                        "Missing attachment file `{relative}` for memory `{memory_id}`: {error}"
                    ))
                })?;
                if meta.file_type().is_symlink() {
                    return Err(ImportError::Validation(format!(
                        "Attachment path `{relative}` for memory `{memory_id}` contains a symbolic link."
                    )));
                }
            }
            _ => {
                return Err(ImportError::Validation(format!(
                    "Memory `{memory_id}` has unsafe attachment path `{relative}`."
                )));
            }
        }
    }
    if depth == 0 {
        return Err(ImportError::Validation(format!(
            "Memory `{memory_id}` has incomplete attachment path `{relative}`."
        )));
    }

    let canonical = tokio::fs::canonicalize(&walk).await.map_err(|error| {
        ImportError::Validation(format!(
            "Missing attachment file `{relative}` for memory `{memory_id}`: {error}"
        ))
    })?;
    if !canonical.starts_with(canonical_files_dir) || !canonical.starts_with(canonical_export_dir) {
        return Err(ImportError::Validation(format!(
            "Attachment path `{relative}` for memory `{memory_id}` escapes the export directory."
        )));
    }
    let metadata = tokio::fs::metadata(&canonical).await.map_err(|error| {
        ImportError::Validation(format!("Could not stat `{relative}` for memory `{memory_id}`: {error}"))
    })?;
    if !metadata.is_file() {
        return Err(ImportError::Validation(format!(
            "Attachment path `{relative}` for memory `{memory_id}` is not a regular file."
        )));
    }

    Ok(canonical)
}

async fn verify_file_on_disk(
    path: &Path,
    expected_size: u64,
    expected_sha256: &str,
    memory_id: &str,
    filename: &str,
) -> Result<(), ImportError> {
    let metadata = tokio::fs::metadata(path).await.map_err(|error| {
        ImportError::Validation(format!(
            "Could not stat attachment `{filename}` on memory `{memory_id}`: {error}"
        ))
    })?;
    if metadata.len() != expected_size {
        return Err(ImportError::Validation(format!(
            "Attachment `{filename}` on memory `{memory_id}` size mismatch: manifest says {expected_size}, disk has {}.",
            metadata.len()
        )));
    }

    let mut file = tokio::fs::File::open(path).await.map_err(|error| {
        ImportError::Validation(format!(
            "Could not open attachment `{filename}` on memory `{memory_id}`: {error}"
        ))
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; HASH_CHUNK_BYTES];
    let mut total = 0_u64;
    loop {
        let read = file.read(&mut buffer).await.map_err(|error| {
            ImportError::Validation(format!(
                "Could not read attachment `{filename}` on memory `{memory_id}`: {error}"
            ))
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        total = total.saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
    }
    if total != expected_size {
        return Err(ImportError::Validation(format!(
            "Attachment `{filename}` on memory `{memory_id}` read {total} bytes, expected {expected_size}."
        )));
    }
    let actual_sha = hex_digest(&hasher.finalize());
    if actual_sha != expected_sha256 {
        return Err(ImportError::Validation(format!(
            "Attachment `{filename}` on memory `{memory_id}` SHA-256 mismatch."
        )));
    }

    Ok(())
}

pub fn extract_title_and_body(raw: &str) -> (String, String) {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let trimmed = normalized.trim_start_matches('\n');
    let (raw_first_line, rest) = match trimmed.split_once('\n') {
        Some((first, rest)) => (first, rest),
        None => (trimmed, ""),
    };

    let leading_spaces = raw_first_line.bytes().take_while(|byte| *byte == b' ').count();
    let is_indented_code = leading_spaces >= 4 || raw_first_line.starts_with('\t');

    if !is_indented_code {
        let unindented = &raw_first_line[leading_spaces..];
        let trimmed_line = unindented.trim_end();

        if let Some(heading) = trimmed_line.strip_prefix("# ") {
            let candidate = strip_atx_closing_hashes(heading.trim());
            if !candidate.is_empty() && candidate.chars().count() <= TITLE_MAX_CHARS {
                return (candidate.to_owned(), rest.trim_start_matches('\n').to_owned());
            }
        }

        if let Some(inner) = trimmed_line.strip_prefix("**").and_then(|line| line.strip_suffix("**"))
            && !inner.contains("**")
        {
            let candidate = inner.trim();
            if !candidate.is_empty() && candidate.chars().count() <= TITLE_MAX_CHARS {
                return (candidate.to_owned(), rest.trim_start_matches('\n').to_owned());
            }
        }

        if let Some(after_open) = unindented.strip_prefix("**")
            && let Some(close) = after_open.find("**")
        {
            let bold = &after_open[..close];
            let after_close = &after_open[close + 2..];
            let trailing = after_close.trim_start_matches([' ', '\t']);
            let extracted = if let Some(stripped) = bold.strip_suffix(':') {
                (!trailing.trim().is_empty()).then_some((stripped.trim(), trailing))
            } else {
                trailing
                    .strip_prefix(':')
                    .map(|after_colon| (bold.trim(), after_colon.trim_start_matches([' ', '\t'])))
            };

            if let Some((term, first_body)) = extracted
                && !term.is_empty()
                && term.chars().count() <= TITLE_MAX_CHARS
            {
                let rest_trimmed = rest.trim_start_matches('\n');
                let body = match (first_body.trim().is_empty(), rest_trimmed.is_empty()) {
                    (true, true) => String::new(),
                    (true, false) => rest_trimmed.to_owned(),
                    (false, true) => first_body.to_owned(),
                    (false, false) => format!("{first_body}\n{rest}"),
                };
                return (term.to_owned(), body);
            }
        }
    }

    let derived_plain = trimmed
        .lines()
        .map(text::plain_text)
        .find(|plain| !plain.is_empty())
        .or_else(|| {
            trimmed
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_default();
    let derived = truncate_title(&derived_plain);
    (derived, normalized)
}

fn strip_atx_closing_hashes(heading: &str) -> &str {
    let without_hashes = heading.trim_end_matches('#');
    if without_hashes.len() < heading.len() && without_hashes.chars().last().is_some_and(|ch| ch == ' ' || ch == '\t') {
        without_hashes.trim_end()
    } else {
        heading
    }
}

fn truncate_title(plain: &str) -> String {
    let trimmed = plain.trim();
    if trimmed.chars().count() <= TITLE_MAX_CHARS {
        return trimmed.to_owned();
    }

    let mut cut_bytes = 0;
    let mut last_space = None;
    for (count, (byte_idx, ch)) in trimmed.char_indices().enumerate() {
        if count >= TITLE_MAX_CHARS - 1 {
            cut_bytes = byte_idx;
            break;
        }
        if ch.is_whitespace() {
            last_space = Some(byte_idx);
        }
    }

    let end = match last_space {
        Some(space_idx) if space_idx > 0 => space_idx,
        _ => cut_bytes,
    };
    let mut title = trimmed[..end].trim_end().to_owned();
    title.push('…');
    title
}

fn attachment_submission_hash(user_id: i64, note_id: NoteId, source_id: &str, filename: &str) -> String {
    let mut hasher = Sha256::new();
    hash_part(&mut hasher, b"nook-import");
    hash_part(&mut hasher, &user_id.to_be_bytes());
    hash_part(&mut hasher, &note_id.get().to_be_bytes());
    hash_part(&mut hasher, source_id.as_bytes());
    hash_part(&mut hasher, filename.as_bytes());
    hex_digest(&hasher.finalize())
}

fn hash_part(hasher: &mut Sha256, bytes: &[u8]) {
    let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    hasher.update(len.to_be_bytes());
    hasher.update(bytes);
}

fn is_sha256_hex(raw: &str) -> bool {
    raw.len() == 64 && raw.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}
