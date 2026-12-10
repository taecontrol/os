use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use laravel::console::{Console, clap};
use laravel::db::{self, Condition, col, values};
use laravel::prelude::*;
use laravel::queue::{IntoMiddleware, Queueable, job};
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::{cache, crypt};
use serde::{Deserialize, Serialize};

use super::KEY;
use super::store::{self, Cursor, Filter, NoteId, Summary, Within};
use super::text::{Tags, Terms};
use crate::ai::{AiError, EmbeddingProfile, Embeddings};
use crate::config::ai::Ai;
use crate::config::database::reserve_sqlite_writer;
use crate::connections::fingerprint;
use crate::gate::Admission;
use crate::modules;

pub const RECIPE_VERSION: i64 = 1;
pub const PASSAGE_CHARS: usize = 1_500;
pub const PASSAGE_OVERLAP_CHARS: usize = 200;
pub const COVERED_CHARS: usize = 50_000;
pub const KEYWORDS_ONLY: &str = "Only literal words were matched in this search, because matching by meaning wasn't available. Try other words, or another language, if a note seems missing.";
pub const SWEEP_LIMIT: u64 = 200;
const QUERY_BUDGET: Duration = Duration::from_millis(2_500);
const INDEX_BUDGET: Duration = Duration::from_secs(60);
const SYNC_INDEX_BUDGET: Duration = Duration::from_secs(4);
const DISPATCH_BUDGET: Duration = Duration::from_secs(5);
const QUERY_VECTOR_MINUTES: i64 = 15;
const FUSION_K: f64 = 60.0;
const TITLE_BOOST: f64 = 0.5;
const BLOCKING_SCAN_BYTES: usize = 1024 * 1024;
const RANKED_PREFIX: &str = "r.";
const TOKEN_VERSION: u8 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub id: String,
    pub embedding: EmbeddingProfile,
}

impl Profile {
    pub fn of(embedding: EmbeddingProfile) -> Self {
        let (dimensions, mode) = match embedding.dimensions {
            Some(dimensions) => (dimensions.to_string(), "requested"),
            None => ("native".to_owned(), "native"),
        };
        let canonical = [
            embedding.provider.as_str(),
            embedding.endpoint.as_str(),
            embedding.model.as_str(),
            dimensions.as_str(),
            mode,
            &RECIPE_VERSION.to_string(),
        ]
        .join("\n");

        Self {
            id: fingerprint(&canonical),
            embedding,
        }
    }

    pub async fn current() -> Option<Self> {
        Embeddings::profile().await.map(Self::of)
    }

    async fn ensure(&self) -> laravel::Result<()> {
        db::table("note_embedding_profiles")
            .insert_or_ignore(values! {
                id: self.id.as_str(),
                provider: self.embedding.provider.as_str(),
                model: self.embedding.model.as_str(),
                dimensions: self.embedding.dimensions.map(i64::from),
                recipe_version: RECIPE_VERSION,
                last_attempted_note_id: 0_i64,
                high_water_note_id: 0_i64,
                created_at: laravel::now().timestamp(),
            })
            .await?;

        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ranking {
    Hybrid,
    Keywords,
    Newest,
}

#[derive(Clone, Debug)]
pub enum Continuation {
    Newest(Cursor),
    Ranked(String),
}

impl Continuation {
    pub fn parse(raw: &str) -> Option<Self> {
        if raw.starts_with(RANKED_PREFIX) {
            return Some(Self::Ranked(raw.to_owned()));
        }
        Cursor::parse(raw).map(Self::Newest)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Request {
    pub terms: Terms,
    pub tags: Tags,
    pub limit: u64,
    pub cursor: Option<Continuation>,
}

#[derive(Clone, Debug)]
pub struct Page {
    pub notes: Vec<Summary>,
    pub next_cursor: Option<String>,
    pub ranking: Ranking,
    pub ranking_note: Option<&'static str>,
}

#[derive(Clone, Debug)]
pub enum Searched {
    Page(Page),
    Restart,
}

pub async fn find(within: &Within, admission: &Admission, request: &Request) -> laravel::Result<Searched> {
    if !request.terms.has_words() {
        return browse(within, request).await;
    }

    let context = Context::of(admission, request);
    let now = laravel::now().timestamp().as_second();
    let (ranking, profile, search_id, expires_at, entries, mut cursor_pos, snapshot_stored) = match &request.cursor {
        None => {
            let keyword = keyword_ranks(within, request).await?;
            let ranked = fresh(within, request, keyword).await?;
            let search_id = Uuid::new_v4().to_string();
            let expires_at = ranked.expires_at.unwrap_or(now + QUERY_VECTOR_MINUTES * 60);
            let ttl_seconds = (expires_at - now).max(1);
            let entries = ranked.entries;
            let needs_cursor = entries.len() > usize::try_from(request.limit).unwrap_or(usize::MAX);
            let stored = if needs_cursor {
                cache::put(
                    &snapshot_key(admission.user_id, &search_id),
                    &entries,
                    Duration::from_secs(u64::try_from(ttl_seconds).unwrap_or(1)),
                )
                .await
                .is_ok()
            } else {
                true
            };
            if needs_cursor && !stored {
                tracing::warn!("OS could not cache a ranked search snapshot");
            }
            (
                ranked.ranking,
                ranked.profile,
                search_id,
                expires_at,
                entries,
                0_usize,
                stored,
            )
        }
        Some(Continuation::Newest(_)) => return Ok(Searched::Restart),
        Some(Continuation::Ranked(token)) => {
            let Some(token) = Token::open(token) else {
                return Ok(Searched::Restart);
            };
            if token.context != context || now >= token.expires_at {
                return Ok(Searched::Restart);
            }
            if token.ranking == Ranking::Hybrid {
                let Some(ref expected_profile) = token.profile else {
                    return Ok(Searched::Restart);
                };
                if Profile::current().await.as_ref().map(|profile| &profile.id) != Some(expected_profile) {
                    return Ok(Searched::Restart);
                }
                let qv_key = query_vector_key(expected_profile, request.terms.original());
                if !matches!(cache::get::<CachedVector>(&qv_key).await, Ok(Some(cached)) if now < cached.expires_at) {
                    return Ok(Searched::Restart);
                }
            }
            let start = usize::try_from(token.offset).unwrap_or(usize::MAX);
            let entries =
                match cache::get::<Vec<SnapshotEntry>>(&snapshot_key(admission.user_id, &token.search_id)).await {
                    Ok(Some(entries)) => entries,
                    _ if token.ranking == Ranking::Keywords => {
                        Ranked::keywords(keyword_ranks(within, request).await?).entries
                    }
                    _ => return Ok(Searched::Restart),
                };
            (
                token.ranking,
                token.profile,
                token.search_id,
                token.expires_at,
                entries,
                start,
                true,
            )
        }
    };

    let limit = usize::try_from(request.limit).unwrap_or(usize::MAX);
    let mut notes = Vec::new();
    while notes.len() < limit && cursor_pos < entries.len() {
        let want = limit - notes.len();
        let end = cursor_pos.saturating_add(want).min(entries.len());
        let batch = &entries[cursor_pos..end];
        cursor_pos = end;
        let ids: Vec<i64> = batch.iter().map(|entry| entry.id).collect();
        let expected_versions: HashMap<i64, i64> = batch.iter().map(|entry| (entry.id, entry.version)).collect();
        let passages: HashMap<i64, usize> = batch
            .iter()
            .filter_map(|entry| entry.passage.map(|offset| (entry.id, offset)))
            .collect();
        let hydrated = store::summaries(within, &ids, &request.terms, &request.tags, &passages).await?;
        notes.extend(
            hydrated
                .into_iter()
                .filter(|summary| expected_versions.get(&summary.id.get()) == Some(&summary.version)),
        );
    }

    let can_continue = cursor_pos < entries.len() && (ranking == Ranking::Keywords || snapshot_stored);
    let next_cursor = if can_continue {
        Some(
            Token {
                version: TOKEN_VERSION,
                context,
                ranking,
                profile,
                search_id,
                expires_at,
                offset: u64::try_from(cursor_pos).unwrap_or(u64::MAX),
            }
            .seal()?,
        )
    } else {
        None
    };

    Ok(Searched::Page(Page {
        notes,
        next_cursor,
        ranking,
        ranking_note: (ranking == Ranking::Keywords).then_some(KEYWORDS_ONLY),
    }))
}

pub async fn note_changed(user_id: i64, note_id: NoteId) {
    if Embeddings::profile().await.is_none() {
        return;
    }
    let job = EmbedNote {
        user_id,
        note_id: note_id.get(),
    };
    match tokio::time::timeout(DISPATCH_BUDGET, job.dispatch()).await {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => {
            tracing::error!(%error, user_id, note_id = note_id.get(), "OS could not queue indexing a note by meaning");
        }
        Err(_) => {
            tracing::warn!(
                user_id,
                note_id = note_id.get(),
                "Queueing note meaning indexing timed out; the sweep will catch up"
            );
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Indexed {
    Stored,
    Current,
    Stale,
    Missing,
    Paused,
    NotConfigured,
}

#[derive(Debug)]
pub enum IndexFailure {
    Ai(AiError),
    Database(laravel::Error),
}

impl From<laravel::Error> for IndexFailure {
    fn from(error: laravel::Error) -> Self {
        Self::Database(error)
    }
}

#[derive(db::FromRow, Clone, PartialEq, Eq)]
struct Content {
    title: String,
    body: String,
}

#[derive(db::FromRow)]
struct ProfileDimensions {
    dimensions: Option<i64>,
}

enum Published {
    Indexed(Indexed),
    WidthMismatch,
}

pub async fn index(user_id: i64, note_id: i64) -> Result<Indexed, IndexFailure> {
    index_with_budget(user_id, note_id, INDEX_BUDGET).await
}

async fn index_with_budget(user_id: i64, note_id: i64, budget: Duration) -> Result<Indexed, IndexFailure> {
    if !modules::is_on(KEY).await {
        return Ok(Indexed::Paused);
    }
    let Some(profile) = Profile::current().await else {
        return Ok(Indexed::NotConfigured);
    };
    profile.ensure().await?;

    let note = db::table("notes")
        .use_write_connection()
        .filter(col("user_id").eq(user_id) & col("id").eq(note_id));
    let Some(captured): Option<Content> = note.clone().select(["title", "body"]).first().await? else {
        return Ok(Indexed::Missing);
    };
    let stored = db::table("note_embeddings")
        .use_write_connection()
        .filter(col("user_id").eq(user_id) & col("note_id").eq(note_id) & col("profile_id").eq(profile.id.as_str()))
        .count()
        .await?;
    if stored > 0 {
        return Ok(Indexed::Current);
    }

    let response = Embeddings::of(passages(&captured.title, &captured.body))
        .timeout(budget)
        .generate_with(&profile.embedding)
        .await
        .map_err(IndexFailure::Ai)?;
    let width = response
        .embeddings
        .first()
        .map(Vec::len)
        .filter(|width| *width > 0)
        .and_then(|width| i64::try_from(width).ok())
        .ok_or(IndexFailure::Ai(AiError::Malformed))?;
    let chunks = i64::try_from(response.embeddings.len()).map_err(|_| IndexFailure::Ai(AiError::Malformed))?;
    let packed = pack(&response.embeddings);

    let published = db::transaction_with_attempts(3, async |_| {
        reserve_sqlite_writer().await?;
        if !modules::is_on_locked(KEY).await? {
            return Ok(Published::Indexed(Indexed::Paused));
        }
        let current: Option<Content> = note.clone().lock_for_update().select(["title", "body"]).first().await?;
        match current {
            None => return Ok(Published::Indexed(Indexed::Missing)),
            Some(current) if current != captured => return Ok(Published::Indexed(Indexed::Stale)),
            Some(_) => {}
        }

        let profile_row: Option<ProfileDimensions> = db::table("note_embedding_profiles")
            .use_write_connection()
            .filter(col("id").eq(profile.id.as_str()))
            .lock_for_update()
            .select(["dimensions"])
            .first()
            .await?;
        match profile_row.and_then(|row| row.dimensions) {
            Some(expected) if expected != width => return Ok(Published::WidthMismatch),
            Some(_) => {}
            None => {
                db::table("note_embedding_profiles")
                    .filter(col("id").eq(profile.id.as_str()))
                    .update(values! { dimensions: width })
                    .await?;
            }
        }

        db::table("note_embeddings")
            .filter(col("user_id").eq(user_id) & col("note_id").eq(note_id) & col("profile_id").eq(profile.id.as_str()))
            .delete()
            .await?;
        db::table("note_embeddings")
            .insert(values! {
                user_id: user_id,
                note_id: note_id,
                profile_id: profile.id.as_str(),
                chunks: chunks,
                embedding: packed.clone(),
                updated_at: laravel::now().timestamp(),
            })
            .await?;

        Ok(Published::Indexed(Indexed::Stored))
    })
    .await?;

    match published {
        Published::Indexed(indexed) => Ok(indexed),
        Published::WidthMismatch => Err(IndexFailure::Ai(AiError::Malformed)),
    }
}

pub fn passages(title: &str, body: &str) -> Vec<String> {
    let chars: Vec<char> = body.chars().take(COVERED_CHARS).collect();
    if chars.iter().all(|ch| ch.is_whitespace()) {
        return vec![title.to_owned()];
    }

    let mut passages = Vec::new();
    let mut start = 0;
    loop {
        let end = (start + PASSAGE_CHARS).min(chars.len());
        let passage: String = chars[start..end].iter().collect();
        passages.push(format!("{title}\n\n{}", passage.trim()));
        if end == chars.len() {
            return passages;
        }
        start = end - PASSAGE_OVERLAP_CHARS;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Swept {
    pub indexed: u64,
    pub skipped: u64,
    pub halted: Option<Halt>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Halt {
    Paused,
    NotConfigured,
    CoolingDown,
}

#[derive(db::FromRow)]
struct Scan {
    last_attempted_note_id: i64,
    high_water_note_id: i64,
    retry_after: Option<Timestamp>,
}

#[derive(db::FromRow)]
struct Pending {
    user_id: i64,
    id: i64,
}

pub async fn sweep(limit: u64) -> laravel::Result<Swept> {
    let halted = |halt| Swept {
        halted: Some(halt),
        ..Swept::default()
    };
    if modules::installed_switch(KEY).await? != Some(modules::Switch::On) {
        return Ok(halted(Halt::Paused));
    }
    let Some(profile) = Profile::current().await else {
        return Ok(halted(Halt::NotConfigured));
    };
    profile.ensure().await?;

    let scans = db::table("note_embedding_profiles")
        .use_write_connection()
        .filter(col("id").eq(profile.id.as_str()));
    let scan: Scan = scans
        .clone()
        .select(["last_attempted_note_id", "high_water_note_id", "retry_after"])
        .first()
        .await?
        .ok_or_else(|| laravel::Error::msg("An embedding profile vanished right after OS saved it."))?;
    let now = laravel::now().timestamp();
    if scan.retry_after.is_some_and(|retry_after| retry_after > now) {
        return Ok(halted(Halt::CoolingDown));
    }

    let (mut cursor, high_water) = if scan.last_attempted_note_id >= scan.high_water_note_id {
        let highest: Option<i64> = db::table("notes").use_write_connection().max("id").await?;
        (0, highest.unwrap_or(0))
    } else {
        (scan.last_attempted_note_id, scan.high_water_note_id)
    };

    let embedded = db::table("note_embeddings").filter(
        col("note_embeddings.user_id").eq(col("notes.user_id"))
            & col("note_embeddings.note_id").eq(col("notes.id"))
            & col("note_embeddings.profile_id").eq(profile.id.as_str()),
    );
    let pending: Vec<Pending> = db::table("notes")
        .use_write_connection()
        .filter(col("notes.id").gt(cursor) & col("notes.id").le(high_water))
        .filter(!db::exists(embedded))
        .select(["notes.user_id", "notes.id"])
        .order_by(col("notes.id").asc())
        .limit(limit)
        .get()
        .await?;
    let finished_pass = (pending.len() as u64) < limit;

    let mut swept = Swept::default();
    let mut retry_after: Option<Timestamp> = None;
    for note in &pending {
        match index(note.user_id, note.id).await {
            Ok(Indexed::Paused) => {
                swept.halted = Some(Halt::Paused);
                break;
            }
            Ok(Indexed::NotConfigured) => {
                swept.halted = Some(Halt::NotConfigured);
                break;
            }
            Ok(_) => swept.indexed += 1,
            Err(IndexFailure::Ai(error)) if error.is_transient() => {
                let wait = match error {
                    AiError::RateLimited(Some(wait)) => wait,
                    _ => crate::ai::openrouter::DEFAULT_COOL_DOWN,
                };
                cursor = note.id;
                let seconds = i64::try_from(wait.as_secs()).unwrap_or(60);
                retry_after = Some(now.checked_add(seconds.seconds()).unwrap_or(now));
                swept.halted = Some(Halt::CoolingDown);
                break;
            }
            Err(IndexFailure::Ai(_)) => swept.skipped += 1,
            Err(IndexFailure::Database(error)) => {
                record_scan(&profile, cursor, high_water, None).await?;
                return Err(error);
            }
        }
        cursor = note.id;
    }
    if swept.halted.is_none() && finished_pass {
        cursor = high_water;
    }
    record_scan(&profile, cursor, high_water, retry_after).await?;

    Ok(swept)
}

async fn record_scan(
    profile: &Profile,
    cursor: i64,
    high_water: i64,
    retry_after: Option<Timestamp>,
) -> laravel::Result<()> {
    db::table("note_embedding_profiles")
        .filter(col("id").eq(profile.id.as_str()))
        .update(values! {
            last_attempted_note_id: cursor,
            high_water_note_id: high_water,
            retry_after: retry_after,
        })
        .await?;

    Ok(())
}

#[derive(Queueable)]
pub struct EmbedNote {
    pub user_id: i64,
    pub note_id: i64,
}

#[job(debounce_for = 10.seconds(), max_wait = 60.seconds(), tries = 1, timeout = 2.minutes())]
impl EmbedNote {
    fn debounce_id(&self) -> String {
        format!("{}:{}", self.user_id, self.note_id)
    }

    fn middleware(&self) -> impl IntoMiddleware {
        modules::while_on(KEY)
    }

    async fn handle(self) -> laravel::Result<()> {
        let budget = if laravel::config().section::<laravel::config::queue::Queue>().default == "sync" {
            SYNC_INDEX_BUDGET
        } else {
            INDEX_BUDGET
        };
        match index_with_budget(self.user_id, self.note_id, budget).await {
            Ok(_) => Ok(()),
            Err(IndexFailure::Ai(error)) => {
                tracing::warn!(
                    user_id = self.user_id,
                    note_id = self.note_id,
                    %error,
                    "OS could not index a note by meaning; the daily sweep will try again"
                );
                Ok(())
            }
            Err(IndexFailure::Database(error)) => Err(error),
        }
    }
}

#[derive(Queueable)]
pub struct EmbedStaleNotes;

#[job(tries = 1, timeout = 30.minutes())]
impl EmbedStaleNotes {
    fn middleware(&self) -> impl IntoMiddleware {
        modules::while_on(KEY)
    }

    async fn handle(self) -> laravel::Result<()> {
        let swept = sweep(SWEEP_LIMIT).await?;
        tracing::info!(
            indexed = swept.indexed,
            skipped = swept.skipped,
            "OS swept notes missing their meaning"
        );
        Ok(())
    }
}

#[derive(clap::Parser)]
#[command(
    name = "notes:embed-stale",
    about = "Index notes that have no meaning vectors for the configured embeddings model"
)]
pub struct EmbedStale {
    #[arg(long, default_value_t = SWEEP_LIMIT, help = "The most notes to index in this run")]
    limit: u64,
}

#[laravel::console::command]
impl EmbedStale {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        if self.limit == 0 {
            console.error("Pass a --limit of at least 1.");
            return Ok(1);
        }
        let swept = sweep(self.limit).await?;
        match swept.halted {
            Some(Halt::Paused) => {
                console.warn("Notes is turned off, so no notes were indexed.");
                return Ok(0);
            }
            Some(Halt::NotConfigured) if swept.indexed == 0 => {
                console.warn("OpenRouter embeddings aren't configured, so no notes were indexed.");
                return Ok(0);
            }
            Some(Halt::CoolingDown) => {
                console.warn("OpenRouter asked OS to slow down; run this again later.");
            }
            Some(Halt::NotConfigured) | None => {}
        }
        console.info(format!(
            "Indexed {} notes by meaning and skipped {} that the provider couldn't index.",
            swept.indexed, swept.skipped
        ));

        Ok(0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Context {
    user_id: i64,
    connection_id: i64,
    spaces: Vec<i64>,
    narrowed: Option<i64>,
    query: String,
    tags: Vec<String>,
}

impl Context {
    fn of(admission: &Admission, request: &Request) -> Self {
        let mut spaces = admission.space_ids();
        spaces.sort_unstable();
        let mut tags = request.tags.names();
        tags.sort();
        Self {
            user_id: admission.user_id,
            connection_id: admission.connection_id,
            spaces,
            narrowed: admission.space().map(|space| space.id.get()),
            query: request.terms.original().to_owned(),
            tags,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Token {
    version: u8,
    context: Context,
    ranking: Ranking,
    profile: Option<String>,
    search_id: String,
    expires_at: i64,
    offset: u64,
}

#[derive(Clone, Serialize, Deserialize)]
struct SnapshotEntry {
    id: i64,
    version: i64,
    passage: Option<usize>,
}

#[derive(Clone, Serialize, Deserialize)]
struct CachedVector {
    vector: Vec<f32>,
    expires_at: i64,
}

fn snapshot_key(user_id: i64, search_id: &str) -> String {
    format!("notes:rs:{user_id}:{search_id}")
}

impl Token {
    fn seal(&self) -> laravel::Result<String> {
        Ok(format!("{RANKED_PREFIX}{}", crypt::encrypt(self)?))
    }

    fn open(raw: &str) -> Option<Self> {
        let sealed = raw.strip_prefix(RANKED_PREFIX)?;
        crypt::decrypt::<Self>(sealed)
            .ok()
            .filter(|token| token.version == TOKEN_VERSION)
    }
}

#[derive(Clone, Copy, Debug)]
struct Scored {
    id: i64,
    version: i64,
    updated_at: Timestamp,
    score: f64,
    passage: Option<usize>,
}

struct Ranked {
    entries: Vec<SnapshotEntry>,
    ranking: Ranking,
    profile: Option<String>,
    expires_at: Option<i64>,
}

impl Ranked {
    fn keywords(keyword: Vec<Scored>) -> Self {
        Self {
            entries: keyword
                .into_iter()
                .map(|scored| SnapshotEntry {
                    id: scored.id,
                    version: scored.version,
                    passage: None,
                })
                .collect(),
            ranking: Ranking::Keywords,
            profile: None,
            expires_at: None,
        }
    }

    fn hybrid(keyword: Vec<Scored>, meaning: Vec<Scored>, profile: String, expires_at: i64) -> Self {
        let mut fused: HashMap<i64, Scored> = HashMap::new();
        for list in [keyword, meaning] {
            for (rank, scored) in list.into_iter().enumerate() {
                let contribution = 1.0 / (FUSION_K + rank as f64 + 1.0);
                fused
                    .entry(scored.id)
                    .and_modify(|entry| {
                        entry.score += contribution;
                        if entry.passage.is_none() {
                            entry.passage = scored.passage;
                        }
                    })
                    .or_insert(Scored {
                        score: contribution,
                        ..scored
                    });
            }
        }
        let mut ordered: Vec<Scored> = fused.into_values().collect();
        ordered.sort_by(best_first);

        Self {
            entries: ordered
                .into_iter()
                .map(|scored| SnapshotEntry {
                    id: scored.id,
                    version: scored.version,
                    passage: scored.passage,
                })
                .collect(),
            ranking: Ranking::Hybrid,
            profile: Some(profile),
            expires_at: Some(expires_at),
        }
    }
}

async fn fresh(within: &Within, request: &Request, keyword: Vec<Scored>) -> laravel::Result<Ranked> {
    let Some(profile) = Profile::current().await else {
        return Ok(Ranked::keywords(keyword));
    };
    let rows = meaning_rows(within, request, &profile).await?;
    if rows.is_empty() {
        return Ok(Ranked::keywords(keyword));
    }
    let expected_dims: Option<i64> = db::table("note_embedding_profiles")
        .use_write_connection()
        .filter(col("id").eq(profile.id.as_str()))
        .value("dimensions")
        .await?;
    let cached = match query_vector(&profile, expected_dims, request.terms.original()).await {
        Ok(cached) => cached,
        Err(_) => return Ok(Ranked::keywords(keyword)),
    };

    Ok(Ranked::hybrid(
        keyword,
        scored(rows, cached.vector).await?,
        profile.id,
        cached.expires_at,
    ))
}

async fn browse(within: &Within, request: &Request) -> laravel::Result<Searched> {
    let after = match &request.cursor {
        None => None,
        Some(Continuation::Newest(cursor)) => Some(*cursor),
        Some(Continuation::Ranked(_)) => return Ok(Searched::Restart),
    };
    let found = store::search(
        within,
        &Filter {
            terms: request.terms.clone(),
            tags: request.tags.clone(),
            limit: request.limit,
            after,
        },
    )
    .await?;

    Ok(Searched::Page(Page {
        notes: found.notes,
        next_cursor: found.next.map(|cursor| cursor.to_string()),
        ranking: Ranking::Newest,
        ranking_note: None,
    }))
}

#[derive(db::FromRow)]
struct KeywordRow {
    id: i64,
    version: i64,
    updated_at: Timestamp,
    search_key: String,
}

async fn keyword_ranks(within: &Within, request: &Request) -> laravel::Result<Vec<Scored>> {
    let any_word: Vec<Condition> = request
        .terms
        .word_patterns()
        .into_iter()
        .map(|pattern| db::raw!("notes.search_key LIKE {pattern} ESCAPE '!'").into())
        .collect();
    let rows: Vec<KeywordRow> = within
        .matching(&request.terms.phrase_patterns(), &request.tags)
        .filter(db::any(any_word))
        .select(["notes.id", "notes.version", "notes.updated_at", "notes.search_key"])
        .get()
        .await?;

    let mut seen = HashSet::new();
    let words: Vec<&str> = request
        .terms
        .words()
        .into_iter()
        .filter(|word| seen.insert(*word))
        .collect();
    let mut scored: Vec<Scored> = rows
        .into_iter()
        .map(|row| {
            let title = row.search_key.split('\n').next().unwrap_or_default();
            let score = words
                .iter()
                .map(|word| {
                    let in_note = if row.search_key.contains(word) { 1.0 } else { 0.0 };
                    let in_title = if title.contains(word) { TITLE_BOOST } else { 0.0 };
                    in_note + in_title
                })
                .sum();
            Scored {
                id: row.id,
                version: row.version,
                updated_at: row.updated_at,
                score,
                passage: None,
            }
        })
        .collect();
    scored.sort_by(best_first);

    Ok(scored)
}

#[derive(db::FromRow)]
struct MeaningRow {
    id: i64,
    version: i64,
    updated_at: Timestamp,
    chunks: i64,
    embedding: Vec<u8>,
}

async fn meaning_rows(within: &Within, request: &Request, profile: &Profile) -> laravel::Result<Vec<MeaningRow>> {
    within
        .matching(&request.terms.phrase_patterns(), &request.tags)
        .join(
            "note_embeddings",
            col("note_embeddings.user_id").eq(col("notes.user_id"))
                & col("note_embeddings.note_id").eq(col("notes.id"))
                & col("note_embeddings.profile_id").eq(profile.id.as_str()),
        )
        .select((
            "notes.id",
            "notes.version",
            "notes.updated_at",
            "note_embeddings.chunks",
            "note_embeddings.embedding",
        ))
        .get()
        .await
}

async fn scored(rows: Vec<MeaningRow>, query: Vec<f32>) -> laravel::Result<Vec<Scored>> {
    let floor = laravel::config().section::<Ai>().notes_min_similarity();
    let bytes: usize = rows.iter().map(|row| row.embedding.len()).sum();
    if bytes < BLOCKING_SCAN_BYTES {
        return Ok(nearest(&rows, &query, floor));
    }

    laravel::task::spawn_blocking(move || nearest(&rows, &query, floor))
        .await
        .map_err(|_| laravel::Error::msg("OS could not compare note meanings."))
}

fn nearest(rows: &[MeaningRow], query: &[f32], floor: f64) -> Vec<Scored> {
    let mut scored: Vec<Scored> = rows
        .iter()
        .filter_map(|row| {
            let chunks = usize::try_from(row.chunks).ok().filter(|chunks| *chunks > 0)?;
            let values = unpack(&row.embedding)?;
            if values.len() != chunks * query.len() {
                return None;
            }
            let (best_idx, best) = values
                .chunks_exact(query.len())
                .enumerate()
                .map(|(index, chunk)| {
                    let dot = chunk
                        .iter()
                        .zip(query)
                        .map(|(a, b)| f64::from(*a) * f64::from(*b))
                        .sum::<f64>();
                    (index, dot)
                })
                .fold(
                    (0_usize, f64::NEG_INFINITY),
                    |acc, next| {
                        if next.1 > acc.1 { next } else { acc }
                    },
                );
            let step = PASSAGE_CHARS.saturating_sub(PASSAGE_OVERLAP_CHARS);
            let passage_start = if best_idx > 0 {
                best_idx.saturating_mul(step).saturating_add(PASSAGE_OVERLAP_CHARS)
            } else {
                0
            };
            (best >= floor).then_some(Scored {
                id: row.id,
                version: row.version,
                updated_at: row.updated_at,
                score: best,
                passage: Some(passage_start),
            })
        })
        .collect();
    scored.sort_by(best_first);
    scored
}

fn best_first(left: &Scored, right: &Scored) -> Ordering {
    right
        .score
        .total_cmp(&left.score)
        .then_with(|| right.updated_at.cmp(&left.updated_at))
        .then_with(|| right.id.cmp(&left.id))
}

pub fn query_vector_key(profile_id: &str, query: &str) -> String {
    format!("notes:qv:{}", fingerprint(&format!("{profile_id}\n{query}")))
}

async fn query_vector(profile: &Profile, expected_dims: Option<i64>, query: &str) -> Result<CachedVector, AiError> {
    let key = query_vector_key(&profile.id, query);
    let now = laravel::now().timestamp().as_second();
    if let Ok(Some(cached)) = cache::get::<CachedVector>(&key).await
        && now < cached.expires_at
        && expected_dims.is_none_or(|expected| i64::try_from(cached.vector.len()).ok() == Some(expected))
    {
        return Ok(cached);
    }

    let response = Embeddings::of([query])
        .timeout(QUERY_BUDGET)
        .generate_with(&profile.embedding)
        .await?;
    let vector = response.embeddings.into_iter().next().ok_or(AiError::Malformed)?;
    if let Some(expected) = expected_dims
        && i64::try_from(vector.len()).ok() != Some(expected)
    {
        return Err(AiError::Malformed);
    }
    let cached = CachedVector {
        vector,
        expires_at: now + QUERY_VECTOR_MINUTES * 60,
    };
    if cache::put(&key, &cached, QUERY_VECTOR_MINUTES.minutes()).await.is_err() {
        tracing::warn!("OS could not cache a search's meaning vector");
    }

    Ok(cached)
}

pub fn pack(vectors: &[Vec<f32>]) -> Vec<u8> {
    vectors
        .iter()
        .flat_map(|vector| vector.iter().flat_map(|value| value.to_le_bytes()))
        .collect()
}

pub fn unpack(bytes: &[u8]) -> Option<Vec<f32>> {
    let (quads, rest) = bytes.as_chunks::<4>();
    if quads.is_empty() || !rest.is_empty() {
        return None;
    }
    let values: Vec<f32> = quads.iter().map(|quad| f32::from_le_bytes(*quad)).collect();
    if values.iter().any(|value| !value.is_finite()) {
        return None;
    }
    Some(values)
}
