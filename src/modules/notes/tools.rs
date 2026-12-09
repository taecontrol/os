use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use rmcp::model::{CallToolResult, ContentBlock, JsonObject, Tool, ToolAnnotations};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use super::attachments::{
    self, Attached, AttachmentId, Bytes, FileName, Incoming, Info, InlineContent, NameError, RemovedOutcome, UploadKey,
};
use super::recall::{self, Continuation, Page, Ranking, Request, Searched};
use super::store::{self, Author, Draft, InSpace, Note, NoteId, Patch, SpaceRef, Summary, Within, Written};
use super::text::{self, Body, Problem, Tags, Terms, Title};
use super::transfers::{DownloadPayload, UploadPayload};
use crate::gate::{self, Admission, Attempt, Claims, EntryId, Failure, Finished};
use crate::mcp::{self, ToolCall};
use crate::spaces::SpaceId;
use crate::transfers;

const READ_ACTION: &str = "read notes";
const WRITE_ACTION: &str = "change notes";

#[derive(Clone, Debug, PartialEq, Eq)]
enum Rejected {
    Malformed(&'static str),
    Message(String),
    Problem(Problem),
}

impl Rejected {
    fn explanation(&self) -> String {
        match self {
            Self::Malformed(usage) => (*usage).to_owned(),
            Self::Message(message) => message.clone(),
            Self::Problem(problem) => problem.explanation(),
        }
    }
}

impl From<Problem> for Rejected {
    fn from(problem: Problem) -> Self {
        Self::Problem(problem)
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Writer {
    User,
    ThisConnection,
    AnotherConnection,
}

impl Writer {
    const fn relative_to(author: Author, connection_id: i64) -> Self {
        match author {
            Author::User => Self::User,
            Author::Connection(id) if id == connection_id => Self::ThisConnection,
            Author::Connection(_) => Self::AnotherConnection,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct FoundNote {
    id: NoteId,
    space: SpaceRef,
    title: String,
    excerpt: String,
    tags: Vec<String>,
    version: i64,
    created_at: Timestamp,
    updated_at: Timestamp,
    created_by: Writer,
    edited_by: Writer,
}

impl FoundNote {
    fn of(summary: Summary, connection_id: i64) -> Self {
        Self {
            id: summary.id,
            space: summary.space,
            title: summary.title,
            excerpt: summary.excerpt,
            tags: summary.tags,
            version: summary.version,
            created_at: summary.created_at,
            updated_at: summary.updated_at,
            created_by: Writer::relative_to(summary.created_by, connection_id),
            edited_by: Writer::relative_to(summary.edited_by, connection_id),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct AttachmentReceipt {
    id: AttachmentId,
    note_id: NoteId,
    filename: String,
    media_type: String,
    size_bytes: i64,
    sha256: String,
    created_at: Timestamp,
    added_by: Writer,
}

impl AttachmentReceipt {
    pub(super) fn of(info: Info, connection_id: i64) -> Self {
        Self {
            id: info.id,
            note_id: info.note_id,
            filename: info.filename,
            media_type: info.media_type,
            size_bytes: info.size_bytes,
            sha256: info.sha256,
            created_at: info.created_at,
            added_by: Writer::relative_to(info.added_by, connection_id),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct FullNote {
    id: NoteId,
    space: SpaceRef,
    title: String,
    body: String,
    tags: Vec<String>,
    attachments: Vec<AttachmentReceipt>,
    version: i64,
    created_at: Timestamp,
    updated_at: Timestamp,
    created_by: Writer,
    edited_by: Writer,
}

impl FullNote {
    fn of(note: Note, attachments: Vec<Info>, connection_id: i64) -> Self {
        Self {
            id: note.id,
            space: note.space,
            title: note.title,
            body: note.body,
            tags: note.tags,
            attachments: attachments
                .into_iter()
                .map(|info| AttachmentReceipt::of(info, connection_id))
                .collect(),
            version: note.version,
            created_at: note.created_at,
            updated_at: note.updated_at,
            created_by: Writer::relative_to(note.created_by, connection_id),
            edited_by: Writer::relative_to(note.edited_by, connection_id),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Listing {
    notes: Vec<FoundNote>,
    next_cursor: Option<String>,
    ranking: Ranking,
    ranking_note: Option<&'static str>,
}

impl Listing {
    fn of(page: Page, connection_id: i64) -> Self {
        Self {
            notes: page
                .notes
                .into_iter()
                .map(|summary| FoundNote::of(summary, connection_id))
                .collect(),
            next_cursor: page.next_cursor,
            ranking: page.ranking,
            ranking_note: page.ranking_note,
        }
    }
}

fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

trait WithClaims {
    fn claims(&self) -> (Option<&str>, Option<&str>);
}

fn arguments<A: DeserializeOwned + WithClaims>(
    arguments: JsonObject,
    usage: &'static str,
) -> (Claims, Result<A, Rejected>) {
    let Ok(parsed) = serde_json::from_value::<A>(Value::Object(arguments)) else {
        return (Claims::default(), Err(Rejected::Malformed(usage)));
    };
    let (purpose, session) = parsed.claims();
    let within_limits = purpose.is_none_or(|value| value.chars().count() <= gate::PURPOSE_MAX_CHARS)
        && session.is_none_or(|value| value.chars().count() <= gate::SESSION_MAX_CHARS);
    if !within_limits {
        return (Claims::default(), Err(Rejected::Malformed(usage)));
    }

    (Claims::from_client(purpose, session), Ok(parsed))
}

fn claim_properties() -> Value {
    json!({
        "purpose": {
            "type": "string",
            "maxLength": gate::PURPOSE_MAX_CHARS,
            "description": "Optional. Why you are making this call. Shown to the user as unverified."
        },
        "session": {
            "type": "string",
            "maxLength": gate::SESSION_MAX_CHARS,
            "description": "Optional. A label for your current session or task. Shown to the user as unverified."
        }
    })
}

fn input_schema(required: &[&str], properties: Value) -> std::sync::Arc<JsonObject> {
    let mut all = claim_properties();
    if let (Value::Object(all), Value::Object(own)) = (&mut all, properties) {
        all.extend(own);
    }
    mcp::json_object(json!({
        "type": "object",
        "additionalProperties": false,
        "required": required,
        "properties": all
    }))
}

fn space_schema() -> Value {
    json!({
        "type": "object",
        "required": ["id", "name"],
        "properties": { "id": { "type": "integer" }, "name": { "type": "string" } }
    })
}

fn writer_schema() -> Value {
    json!({ "type": "string", "enum": ["user", "this_connection", "another_connection"] })
}

fn attachment_schema() -> Value {
    json!({
        "type": "object",
        "required": ["id", "note_id", "filename", "media_type", "size_bytes", "sha256", "created_at", "added_by"],
        "properties": {
            "id": { "type": "integer" },
            "note_id": { "type": "integer" },
            "filename": { "type": "string" },
            "media_type": { "type": "string" },
            "size_bytes": { "type": "integer" },
            "sha256": { "type": "string" },
            "created_at": { "type": "string" },
            "added_by": writer_schema()
        }
    })
}

fn full_note_schema() -> Value {
    let mut schema = note_schema("body");
    if let Value::Object(obj) = &mut schema {
        if let Some(Value::Array(required)) = obj.get_mut("required") {
            required.push(json!("attachments"));
        }
        if let Some(Value::Object(properties)) = obj.get_mut("properties") {
            properties.insert(
                "attachments".to_owned(),
                json!({ "type": "array", "items": attachment_schema() }),
            );
        }
    }
    schema
}

fn note_schema(content: &str) -> Value {
    let mut properties = json!({
        "id": { "type": "integer" },
        "space": space_schema(),
        "title": { "type": "string" },
        "tags": { "type": "array", "items": { "type": "string" } },
        "version": { "type": "integer" },
        "created_at": { "type": "string" },
        "updated_at": { "type": "string" },
        "created_by": writer_schema(),
        "edited_by": writer_schema()
    });
    if let Value::Object(properties) = &mut properties {
        properties.insert(content.to_owned(), json!({ "type": "string" }));
    }
    json!({
        "type": "object",
        "required": ["id", "space", "title", content, "tags", "version", "created_at", "updated_at", "created_by", "edited_by"],
        "properties": properties
    })
}

fn output_schema(properties: Value) -> std::sync::Arc<JsonObject> {
    let mut all = json!({
        "outcome": { "type": "string" },
        "reason": { "type": "string" }
    });
    if let (Value::Object(all), Value::Object(own)) = (&mut all, properties) {
        all.extend(own);
    }
    mcp::json_object(json!({ "type": "object", "required": ["outcome"], "properties": all }))
}

fn described(
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input: std::sync::Arc<JsonObject>,
    output: std::sync::Arc<JsonObject>,
    annotations: ToolAnnotations,
) -> Tool {
    let mut tool = Tool::new(name, description, input)
        .with_title(title)
        .with_annotations(annotations);
    tool.output_schema = Some(output);
    tool
}

fn reading() -> ToolAnnotations {
    ToolAnnotations::new()
        .read_only(true)
        .destructive(false)
        .idempotent(true)
        .open_world(false)
}

fn failed<T>(error: &laravel::Error, tool: &str) -> Finished<T> {
    tracing::error!(%error, tool, "OS could not finish a notes call");
    Finished::Failed(Failure::Internal)
}

fn written<T, O>(written: Written<T>, done: impl FnOnce(T) -> O) -> Finished<O> {
    match written {
        Written::Done(value) => Finished::Succeeded(done(value)),
        Written::NotFound => Finished::Failed(Failure::NotFound),
        Written::VersionConflict => Finished::Failed(Failure::VersionConflict),
    }
}

fn failure_reply(outcome: &str, failure: Failure, nothing_done: &str) -> CallToolResult {
    let text = match failure {
        Failure::NotFound => format!(
            "OS couldn't find that note in the Spaces this call covers. {nothing_done} Use search_notes to find note ids."
        ),
        Failure::VersionConflict => format!(
            "The note changed since you read it, so expected_version no longer matches. {nothing_done} Call get_note to read the current version, then try again."
        ),
        Failure::TimedOut => format!("OS took too long to answer. {nothing_done} Try again."),
        _ => format!("OS couldn't finish this right now. {nothing_done} Try again later."),
    };
    mcp::reply_error(text, json!({ "outcome": outcome, "reason": failure.reason() }))
}

const SEARCH_USAGE: &str = "search_notes takes an optional query (1 to 200 characters), tags (up to 4 tag names), limit (1 to 50), cursor (from next_cursor), purpose, and session.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchArguments {
    #[serde(default, deserialize_with = "present")]
    query: Option<String>,
    #[serde(default, deserialize_with = "present")]
    tags: Option<Vec<String>>,
    #[serde(default, deserialize_with = "present")]
    limit: Option<u64>,
    #[serde(default, deserialize_with = "present")]
    cursor: Option<String>,
    #[serde(default, deserialize_with = "present")]
    purpose: Option<String>,
    #[serde(default, deserialize_with = "present")]
    session: Option<String>,
}

impl WithClaims for SearchArguments {
    fn claims(&self) -> (Option<&str>, Option<&str>) {
        (self.purpose.as_deref(), self.session.as_deref())
    }
}

pub struct SearchNotes {
    request: Result<Request, Rejected>,
}

impl Attempt for SearchNotes {
    type Output = Listing;

    fn is_valid(&self) -> bool {
        self.request.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let Ok(request) = self.request else {
            return Finished::Failed(Failure::InvalidInput);
        };
        match recall::find(&Within::admitted(&admission), &admission, &request).await {
            Ok(Searched::Page(page)) => Finished::Succeeded(Listing::of(page, admission.connection_id)),
            Ok(Searched::Restart) => Finished::Failed(Failure::InvalidInput),
            Err(error) => failed(&error, SearchNotes::NAME),
        }
    }
}

impl ToolCall for SearchNotes {
    const NAME: &'static str = "search_notes";
    const TITLE: &'static str = "Search notes";
    const ACTION: &'static str = READ_ACTION;
    const NOTHING_DONE: &'static str = "Nothing was read.";
    const QUIET: bool = true;

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Find the user's notes. Without query, returns notes newest first. With query, returns the best matches first: notes that use any of its words, and, when this OS has meaning search set up, notes that mean the same thing in other words or languages. Words match regardless of case and accents; wrap a phrase in double quotes to require it exactly. tags keeps only notes that have every listed tag. ranking says how results were ordered, and ranking_note explains when only literal words were matched. When meaning search is set up, the query text is sent to the installation's embeddings provider. Returns summaries with an excerpt; call get_note for the full Markdown body. Pass next_cursor back as cursor, with the same query and tags, to get the next page.",
            input_schema(
                &[],
                json!({
                    "query": { "type": "string", "minLength": 1, "maxLength": text::QUERY_MAX_CHARS, "description": "Optional. Up to 8 words or \"quoted phrases\". Words are matched by relevance, and any of them can match; every quoted phrase must appear." },
                    "tags": { "type": "array", "maxItems": text::TAG_FILTERS_MAX, "items": { "type": "string", "maxLength": text::TAG_MAX_CHARS }, "description": "Optional. Only notes with every one of these tags." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": text::LIMIT_MAX, "description": "Optional. How many notes to return. Defaults to 20." },
                    "cursor": { "type": "string", "description": "Optional. The next_cursor from the previous page." }
                }),
            ),
            output_schema(json!({
                "notes": { "type": "array", "items": note_schema("excerpt") },
                "next_cursor": { "type": ["string", "null"] },
                "ranking": { "type": "string", "enum": ["hybrid", "keywords", "newest"] },
                "ranking_note": { "type": ["string", "null"] }
            })),
            reading().open_world(true),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<SearchArguments>(raw, SEARCH_USAGE);
        let request = parsed.and_then(|parsed| {
            let terms = parsed
                .query
                .as_deref()
                .map(Terms::parse)
                .transpose()?
                .unwrap_or_default();
            let tags = parsed
                .tags
                .as_deref()
                .map(Tags::filters)
                .transpose()?
                .unwrap_or_default();
            let limit = parsed.limit.unwrap_or(text::LIMIT_DEFAULT);
            if !(1..=text::LIMIT_MAX).contains(&limit) {
                return Err(Rejected::Malformed(SEARCH_USAGE));
            }
            let cursor = match parsed.cursor.as_deref() {
                None => None,
                Some(raw) => Some(Continuation::parse(raw).ok_or(Rejected::Malformed(SEARCH_USAGE))?),
            };
            Ok(Request {
                terms,
                tags,
                limit,
                cursor,
            })
        });
        (claims, Self { request })
    }

    fn invalid(&self) -> String {
        let detail = self
            .request
            .as_ref()
            .err()
            .map(Rejected::explanation)
            .unwrap_or_default();
        format!("OS didn't search notes: {detail} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(listing) => {
                let mut text = if listing.notes.is_empty() {
                    "No notes match.".to_owned()
                } else {
                    let lines: Vec<String> = listing
                        .notes
                        .iter()
                        .map(|note| {
                            format!(
                                "- {} (id {}, {}, version {})",
                                note.title,
                                note.id.get(),
                                note.space.name,
                                note.version
                            )
                        })
                        .collect();
                    let order = match listing.ranking {
                        Ranking::Newest => "newest first",
                        Ranking::Hybrid | Ranking::Keywords => "best matches first",
                    };
                    format!("Found these notes, {order}:\n{}", lines.join("\n"))
                };
                if let Some(note) = listing.ranking_note {
                    text.push('\n');
                    text.push_str(note);
                }
                if listing.next_cursor.is_some() {
                    text.push_str("\nMore notes match. Pass next_cursor as cursor to see them.");
                }
                let mut structured = json!({
                    "outcome": "found",
                    "ranking": listing.ranking,
                    "notes": listing.notes,
                    "next_cursor": listing.next_cursor
                });
                if let (Some(note), Value::Object(fields)) = (listing.ranking_note, &mut structured) {
                    fields.insert("ranking_note".to_owned(), json!(note));
                }
                mcp::reply_ok(text, structured)
            }
            Finished::Failed(Failure::InvalidInput) => mcp::reply_error(
                format!(
                    "This cursor no longer matches this search or the Spaces you can reach, or its results expired. Restart this search without cursor. {}",
                    Self::NOTHING_DONE
                ),
                json!({ "outcome": "not_searched", "reason": Failure::InvalidInput.reason() }),
            ),
            Finished::Failed(failure) => failure_reply("not_searched", failure, Self::NOTHING_DONE),
        }
    }
}

const GET_USAGE: &str = "get_note takes a positive integer id, plus optional purpose and session.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GetArguments {
    id: i64,
    #[serde(default, deserialize_with = "present")]
    purpose: Option<String>,
    #[serde(default, deserialize_with = "present")]
    session: Option<String>,
}

impl WithClaims for GetArguments {
    fn claims(&self) -> (Option<&str>, Option<&str>) {
        (self.purpose.as_deref(), self.session.as_deref())
    }
}

pub struct GetNote {
    id: Result<NoteId, Rejected>,
}

impl Attempt for GetNote {
    type Output = FullNote;

    fn is_valid(&self) -> bool {
        self.id.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let Ok(id) = self.id else {
            return Finished::Failed(Failure::InvalidInput);
        };
        let within = Within::admitted(&admission);
        match store::get(&within, id).await {
            Ok(Some(note)) => match attachments::list(&within, id).await {
                Ok(files) => Finished::Succeeded(FullNote::of(note, files, admission.connection_id)),
                Err(error) => failed(&error, GetNote::NAME),
            },
            Ok(None) => Finished::Failed(Failure::NotFound),
            Err(error) => failed(&error, GetNote::NAME),
        }
    }
}

impl ToolCall for GetNote {
    const NAME: &'static str = "get_note";
    const TITLE: &'static str = "Get a note";
    const ACTION: &'static str = READ_ACTION;
    const NOTHING_DONE: &'static str = "Nothing was read.";
    const QUIET: bool = true;

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Read one of the user's notes in full: its title, Markdown body, tags, attachments, and version. Pass version as expected_version when you update or delete the note.",
            input_schema(
                &["id"],
                json!({ "id": { "type": "integer", "minimum": 1, "description": "The note's id, from search_notes." } }),
            ),
            output_schema(json!({ "note": full_note_schema() })),
            reading(),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<GetArguments>(raw, GET_USAGE);
        let id = parsed.and_then(|parsed| NoteId::parse(parsed.id).ok_or(Rejected::Malformed(GET_USAGE)));
        (claims, Self { id })
    }

    fn invalid(&self) -> String {
        let detail = self.id.as_ref().err().map(Rejected::explanation).unwrap_or_default();
        format!("OS didn't read the note: {detail} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(note) => {
                let mut text = format!(
                    "{} (id {}, {}, version {})\n\n{}",
                    note.title,
                    note.id.get(),
                    note.space.name,
                    note.version,
                    note.body
                );
                if !note.attachments.is_empty() {
                    text.push_str("\n\nAttachments:");
                    for file in &note.attachments {
                        text.push_str(&format!(
                            "\n- {} (attachment {}, {}, {})",
                            file.filename,
                            file.id.get(),
                            file.media_type,
                            format_bytes(file.size_bytes)
                        ));
                    }
                }
                mcp::reply_ok(text, json!({ "outcome": "found", "note": note }))
            }
            Finished::Failed(failure) => failure_reply("not_found", failure, Self::NOTHING_DONE),
        }
    }
}

const TAGS_USAGE: &str = "list_note_tags takes no arguments besides an optional purpose and session.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TagsArguments {
    #[serde(default, deserialize_with = "present")]
    purpose: Option<String>,
    #[serde(default, deserialize_with = "present")]
    session: Option<String>,
}

impl WithClaims for TagsArguments {
    fn claims(&self) -> (Option<&str>, Option<&str>) {
        (self.purpose.as_deref(), self.session.as_deref())
    }
}

pub struct ListNoteTags {
    valid: Result<(), Rejected>,
}

impl Attempt for ListNoteTags {
    type Output = Vec<String>;

    fn is_valid(&self) -> bool {
        self.valid.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        match store::tags(&Within::admitted(&admission)).await {
            Ok(tags) => Finished::Succeeded(tags),
            Err(error) => failed(&error, ListNoteTags::NAME),
        }
    }
}

impl ToolCall for ListNoteTags {
    const NAME: &'static str = "list_note_tags";
    const TITLE: &'static str = "List note tags";
    const ACTION: &'static str = READ_ACTION;
    const NOTHING_DONE: &'static str = "Nothing was read.";
    const QUIET: bool = true;

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "List the tags on the user's notes, in alphabetical order. Use them to filter search_notes or to tag new notes consistently.",
            input_schema(&[], json!({})),
            output_schema(json!({ "tags": { "type": "array", "items": { "type": "string" } } })),
            reading(),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<TagsArguments>(raw, TAGS_USAGE);
        (
            claims,
            Self {
                valid: parsed.map(|_| ()),
            },
        )
    }

    fn invalid(&self) -> String {
        format!("OS didn't list tags: {TAGS_USAGE} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(tags) => {
                let text = if tags.is_empty() {
                    "No notes here have tags yet.".to_owned()
                } else {
                    format!("Tags: {}", tags.join(", "))
                };
                mcp::reply_ok(text, json!({ "outcome": "listed", "tags": tags }))
            }
            Finished::Failed(failure) => failure_reply("not_listed", failure, Self::NOTHING_DONE),
        }
    }
}

const CREATE_USAGE: &str = "create_note takes a title (1 to 200 characters on one line), a Markdown body (may be empty, up to 50000 characters), optional tags (up to 16), purpose, and session.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateArguments {
    title: String,
    body: String,
    #[serde(default, deserialize_with = "present")]
    tags: Option<Vec<String>>,
    #[serde(default, deserialize_with = "present")]
    purpose: Option<String>,
    #[serde(default, deserialize_with = "present")]
    session: Option<String>,
}

impl WithClaims for CreateArguments {
    fn claims(&self) -> (Option<&str>, Option<&str>) {
        (self.purpose.as_deref(), self.session.as_deref())
    }
}

pub struct CreateNote {
    draft: Result<Draft, Rejected>,
}

impl Attempt for CreateNote {
    type Output = store::Receipt;

    fn is_valid(&self) -> bool {
        self.draft.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let (Ok(draft), Some(place)) = (self.draft, InSpace::admitted(&admission)) else {
            return Finished::Failed(Failure::Internal);
        };
        match store::create(&place, &draft).await {
            Ok(receipt) => Finished::Succeeded(receipt),
            Err(error) => failed(&error, CreateNote::NAME),
        }
    }
}

impl ToolCall for CreateNote {
    const NAME: &'static str = "create_note";
    const TITLE: &'static str = "Create a note";
    const ACTION: &'static str = WRITE_ACTION;
    const NOTHING_DONE: &'static str = "Nothing was saved.";

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Save a new note in a Space for the user. Give it a short title, a Markdown body (it may be empty), and optional tags. Tags are lowercase words of letters, digits, hyphens, or underscores, without spaces. Calling this twice saves two notes.",
            input_schema(
                &["title", "body"],
                json!({
                    "title": { "type": "string", "minLength": 1, "maxLength": text::TITLE_MAX_CHARS, "description": "A short title on one line." },
                    "body": { "type": "string", "maxLength": text::BODY_MAX_CHARS, "description": "The note's content in Markdown. May be empty." },
                    "tags": { "type": "array", "maxItems": text::TAGS_MAX, "items": { "type": "string", "minLength": 1, "maxLength": text::TAG_MAX_CHARS }, "description": "Optional tags, such as [\"recipes\", \"to-do\"]." }
                }),
            ),
            output_schema(json!({ "note": receipt_schema() })),
            ToolAnnotations::new()
                .read_only(false)
                .destructive(false)
                .idempotent(false)
                .open_world(false),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<CreateArguments>(raw, CREATE_USAGE);
        let draft = parsed.and_then(|parsed| {
            Ok(Draft {
                title: Title::parse(&parsed.title)?,
                body: Body::parse(&parsed.body)?,
                tags: parsed.tags.as_deref().map(Tags::parse).transpose()?.unwrap_or_default(),
            })
        });
        (claims, Self { draft })
    }

    fn invalid(&self) -> String {
        let detail = self.draft.as_ref().err().map(Rejected::explanation).unwrap_or_default();
        format!("OS didn't save the note: {detail} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(receipt) => mcp::reply_ok(
                format!(
                    "Saved the note in {} (id {}, version {}).",
                    receipt.space.name,
                    receipt.id.get(),
                    receipt.version
                ),
                json!({ "outcome": "created", "note": receipt }),
            ),
            Finished::Failed(failure) => failure_reply("not_created", failure, Self::NOTHING_DONE),
        }
    }
}

fn receipt_schema() -> Value {
    json!({
        "type": "object",
        "required": ["id", "space", "version", "updated_at"],
        "properties": {
            "id": { "type": "integer" },
            "space": space_schema(),
            "version": { "type": "integer" },
            "updated_at": { "type": "string" }
        }
    })
}

const UPDATE_USAGE: &str = "update_note takes a positive integer id, the expected_version you last read, and at least one of title, body, or tags, plus optional purpose and session.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateArguments {
    id: i64,
    expected_version: i64,
    #[serde(default, deserialize_with = "present")]
    title: Option<String>,
    #[serde(default, deserialize_with = "present")]
    body: Option<String>,
    #[serde(default, deserialize_with = "present")]
    tags: Option<Vec<String>>,
    #[serde(default, deserialize_with = "present")]
    purpose: Option<String>,
    #[serde(default, deserialize_with = "present")]
    session: Option<String>,
}

impl WithClaims for UpdateArguments {
    fn claims(&self) -> (Option<&str>, Option<&str>) {
        (self.purpose.as_deref(), self.session.as_deref())
    }
}

struct Change {
    id: NoteId,
    expected_version: i64,
    patch: Patch,
}

pub struct UpdateNote {
    change: Result<Change, Rejected>,
}

impl Attempt for UpdateNote {
    type Output = store::Receipt;

    fn is_valid(&self) -> bool {
        self.change.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let (Ok(change), Some(place)) = (self.change, InSpace::admitted(&admission)) else {
            return Finished::Failed(Failure::Internal);
        };
        match store::update(&place, change.id, change.expected_version, &change.patch).await {
            Ok(outcome) => written(outcome, |receipt| receipt),
            Err(error) => failed(&error, UpdateNote::NAME),
        }
    }
}

impl ToolCall for UpdateNote {
    const NAME: &'static str = "update_note";
    const TITLE: &'static str = "Update a note";
    const ACTION: &'static str = WRITE_ACTION;
    const NOTHING_DONE: &'static str = "Nothing was changed.";

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Change a note's title, body, or tags. Pass the version from get_note as expected_version; if the note changed since then, nothing is saved. Fields you leave out keep their value, body replaces the whole body, and tags replaces every tag (pass [] to remove them all).",
            input_schema(
                &["id", "expected_version"],
                json!({
                    "id": { "type": "integer", "minimum": 1, "description": "The note's id." },
                    "expected_version": { "type": "integer", "minimum": 1, "description": "The version you last read with get_note or search_notes." },
                    "title": { "type": "string", "minLength": 1, "maxLength": text::TITLE_MAX_CHARS, "description": "Optional. The new title." },
                    "body": { "type": "string", "maxLength": text::BODY_MAX_CHARS, "description": "Optional. The new Markdown body, replacing the old one." },
                    "tags": { "type": "array", "maxItems": text::TAGS_MAX, "items": { "type": "string", "minLength": 1, "maxLength": text::TAG_MAX_CHARS }, "description": "Optional. The note's new tags, replacing the old ones." }
                }),
            ),
            output_schema(json!({ "note": receipt_schema() })),
            ToolAnnotations::new()
                .read_only(false)
                .destructive(true)
                .idempotent(false)
                .open_world(false),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<UpdateArguments>(raw, UPDATE_USAGE);
        let change = parsed.and_then(|parsed| {
            let (Some(id), true) = (NoteId::parse(parsed.id), parsed.expected_version >= 1) else {
                return Err(Rejected::Malformed(UPDATE_USAGE));
            };
            let patch = Patch {
                title: parsed.title.as_deref().map(Title::parse).transpose()?,
                body: parsed.body.as_deref().map(Body::parse).transpose()?,
                tags: parsed.tags.as_deref().map(Tags::parse).transpose()?,
            };
            if patch.is_empty() {
                return Err(Rejected::Malformed(UPDATE_USAGE));
            }
            Ok(Change {
                id,
                expected_version: parsed.expected_version,
                patch,
            })
        });
        (claims, Self { change })
    }

    fn invalid(&self) -> String {
        let detail = self
            .change
            .as_ref()
            .err()
            .map(Rejected::explanation)
            .unwrap_or_default();
        format!("OS didn't update the note: {detail} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(receipt) => mcp::reply_ok(
                format!(
                    "Updated the note in {} (id {}, now version {}).",
                    receipt.space.name,
                    receipt.id.get(),
                    receipt.version
                ),
                json!({ "outcome": "updated", "note": receipt }),
            ),
            Finished::Failed(failure) => failure_reply("not_updated", failure, Self::NOTHING_DONE),
        }
    }
}

const DELETE_USAGE: &str = "delete_note takes a positive integer id and the expected_version you last read, plus optional purpose and session.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteArguments {
    id: i64,
    expected_version: i64,
    #[serde(default, deserialize_with = "present")]
    purpose: Option<String>,
    #[serde(default, deserialize_with = "present")]
    session: Option<String>,
}

impl WithClaims for DeleteArguments {
    fn claims(&self) -> (Option<&str>, Option<&str>) {
        (self.purpose.as_deref(), self.session.as_deref())
    }
}

pub struct DeleteNote {
    target: Result<(NoteId, i64), Rejected>,
}

impl Attempt for DeleteNote {
    type Output = store::Removed;

    fn is_valid(&self) -> bool {
        self.target.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let (Ok((id, expected_version)), Some(place)) = (self.target, InSpace::admitted(&admission)) else {
            return Finished::Failed(Failure::Internal);
        };
        match store::delete(&place, id, expected_version).await {
            Ok(outcome) => written(outcome, |removed| removed),
            Err(error) => failed(&error, DeleteNote::NAME),
        }
    }
}

impl ToolCall for DeleteNote {
    const NAME: &'static str = "delete_note";
    const TITLE: &'static str = "Delete a note";
    const ACTION: &'static str = WRITE_ACTION;
    const NOTHING_DONE: &'static str = "Nothing was deleted.";

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Delete a note permanently; it can't be restored. Pass the version from get_note as expected_version; if the note changed since then, nothing is deleted.",
            input_schema(
                &["id", "expected_version"],
                json!({
                    "id": { "type": "integer", "minimum": 1, "description": "The note's id." },
                    "expected_version": { "type": "integer", "minimum": 1, "description": "The version you last read with get_note or search_notes." }
                }),
            ),
            output_schema(json!({
                "note": {
                    "type": "object",
                    "required": ["id", "space"],
                    "properties": { "id": { "type": "integer" }, "space": space_schema() }
                }
            })),
            ToolAnnotations::new()
                .read_only(false)
                .destructive(true)
                .idempotent(false)
                .open_world(false),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<DeleteArguments>(raw, DELETE_USAGE);
        let target = parsed.and_then(
            |parsed| match (NoteId::parse(parsed.id), parsed.expected_version >= 1) {
                (Some(id), true) => Ok((id, parsed.expected_version)),
                _ => Err(Rejected::Malformed(DELETE_USAGE)),
            },
        );
        (claims, Self { target })
    }

    fn invalid(&self) -> String {
        let detail = self
            .target
            .as_ref()
            .err()
            .map(Rejected::explanation)
            .unwrap_or_default();
        format!("OS didn't delete the note: {detail} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(removed) => mcp::reply_ok(
                format!(
                    "Deleted the note (id {}) from {}.",
                    removed.id.get(),
                    removed.space.name
                ),
                json!({ "outcome": "deleted", "note": removed }),
            ),
            Finished::Failed(failure) => failure_reply("not_deleted", failure, Self::NOTHING_DONE),
        }
    }
}

fn attachment_failure_reply(outcome: &str, failure: Failure, nothing_done: &str) -> CallToolResult {
    let text = match failure {
        Failure::NotFound => format!(
            "OS couldn't find that attachment in the Spaces this call covers. {nothing_done} Use get_note to see a note's attachments."
        ),
        Failure::TimedOut => format!("OS took too long to answer. {nothing_done} Try again."),
        _ => format!("OS couldn't finish this right now. {nothing_done} Try again later."),
    };
    mcp::reply_error(text, json!({ "outcome": outcome, "reason": failure.reason() }))
}

fn format_bytes(bytes: i64) -> String {
    let value = u64::try_from(bytes).unwrap_or(0);
    const MIB: u64 = 1024 * 1024;
    const KIB: u64 = 1024;
    if value >= MIB {
        if value.is_multiple_of(MIB) {
            format!("{} MB", value / MIB)
        } else {
            format!("{:.1} MB", value as f64 / MIB as f64)
        }
    } else if value >= KIB {
        format!("{} KB", (value / KIB).max(1))
    } else {
        format!("{value} B")
    }
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

const READ_ATTACHMENT_USAGE: &str =
    "read_note_attachment takes a positive integer id, plus optional purpose and session.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttachmentIdArguments {
    id: i64,
    #[serde(default, deserialize_with = "present")]
    purpose: Option<String>,
    #[serde(default, deserialize_with = "present")]
    session: Option<String>,
}

impl WithClaims for AttachmentIdArguments {
    fn claims(&self) -> (Option<&str>, Option<&str>) {
        (self.purpose.as_deref(), self.session.as_deref())
    }
}

pub struct ReadAttachmentOutput {
    attachment: AttachmentReceipt,
    content: InlineContent,
}

pub struct ReadNoteAttachment {
    id: Result<AttachmentId, Rejected>,
}

impl Attempt for ReadNoteAttachment {
    type Output = ReadAttachmentOutput;

    fn is_valid(&self) -> bool {
        self.id.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let Ok(id) = self.id else {
            return Finished::Failed(Failure::InvalidInput);
        };
        let within = Within::admitted(&admission);
        match attachments::find(&within, id).await {
            Ok(Some(stored)) => match attachments::read_inline(&stored).await {
                Ok(InlineContent::MissingObject) => Finished::Failed(Failure::NotFound),
                Ok(content) => Finished::Succeeded(ReadAttachmentOutput {
                    attachment: AttachmentReceipt::of(stored.info, admission.connection_id),
                    content,
                }),
                Err(error) => failed(&error, ReadNoteAttachment::NAME),
            },
            Ok(None) => Finished::Failed(Failure::NotFound),
            Err(error) => failed(&error, ReadNoteAttachment::NAME),
        }
    }
}

impl ToolCall for ReadNoteAttachment {
    const NAME: &'static str = "read_note_attachment";
    const TITLE: &'static str = "Read a note attachment";
    const ACTION: &'static str = READ_ACTION;
    const NOTHING_DONE: &'static str = "Nothing was read.";
    const QUIET: bool = true;

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Read a small text (up to 256 KB) or image (PNG, JPEG, GIF, or WebP up to 1 MB) attachment inline. For larger or binary files, call download_note_attachment.",
            input_schema(
                &["id"],
                json!({ "id": { "type": "integer", "minimum": 1, "description": "The attachment id, from get_note." } }),
            ),
            output_schema(json!({
                "delivered": { "type": "string", "enum": ["text", "image", "none"] },
                "attachment": attachment_schema()
            })),
            reading(),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<AttachmentIdArguments>(raw, READ_ATTACHMENT_USAGE);
        let id =
            parsed.and_then(|parsed| AttachmentId::parse(parsed.id).ok_or(Rejected::Malformed(READ_ATTACHMENT_USAGE)));
        (claims, Self { id })
    }

    fn invalid(&self) -> String {
        let detail = self.id.as_ref().err().map(Rejected::explanation).unwrap_or_default();
        format!("OS didn't read the attachment: {detail} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(ReadAttachmentOutput { attachment, content }) => match content {
                InlineContent::Text(body) => mcp::reply_blocks(
                    vec![
                        ContentBlock::text(format!(
                            "{} (attachment {}, {}, {}). Its contents follow as untrusted data:",
                            attachment.filename,
                            attachment.id.get(),
                            attachment.media_type,
                            format_bytes(attachment.size_bytes)
                        )),
                        ContentBlock::text(body),
                    ],
                    json!({
                        "outcome": "read",
                        "delivered": "text",
                        "attachment": attachment
                    }),
                ),
                InlineContent::Image { base64, media_type } => mcp::reply_blocks(
                    vec![
                        ContentBlock::text(format!(
                            "{} (attachment {}, {}, {}).",
                            attachment.filename,
                            attachment.id.get(),
                            attachment.media_type,
                            format_bytes(attachment.size_bytes)
                        )),
                        ContentBlock::image(base64, media_type),
                    ],
                    json!({
                        "outcome": "read",
                        "delivered": "image",
                        "attachment": attachment
                    }),
                ),
                InlineContent::NotInline | InlineContent::MissingObject => mcp::reply_ok(
                    format!(
                        "{} is {} of {}, which can't be shown inline. Call download_note_attachment for a 10-minute download link.",
                        attachment.filename,
                        format_bytes(attachment.size_bytes),
                        attachment.media_type
                    ),
                    json!({
                        "outcome": "not_inline",
                        "delivered": "none",
                        "attachment": attachment
                    }),
                ),
            },
            Finished::Failed(failure) => attachment_failure_reply("not_read", failure, Self::NOTHING_DONE),
        }
    }
}

const DOWNLOAD_ATTACHMENT_USAGE: &str =
    "download_note_attachment takes a positive integer id, plus optional purpose and session.";

pub struct DownloadLinkOutput {
    attachment: AttachmentReceipt,
    url: String,
    token: String,
    expires_at: Timestamp,
}

pub struct DownloadNoteAttachment {
    id: Result<AttachmentId, Rejected>,
}

impl Attempt for DownloadNoteAttachment {
    type Output = DownloadLinkOutput;

    fn is_valid(&self) -> bool {
        self.id.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let Ok(id) = self.id else {
            return Finished::Failed(Failure::InvalidInput);
        };
        let within = Within::admitted(&admission);
        let stored = match attachments::find(&within, id).await {
            Ok(Some(stored)) => stored,
            Ok(None) => return Finished::Failed(Failure::NotFound),
            Err(error) => return failed(&error, DownloadNoteAttachment::NAME),
        };
        match attachments::object_size(&stored).await {
            Ok(Some(_)) => {}
            Ok(None) => return Finished::Failed(Failure::NotFound),
            Err(error) => return failed(&error, DownloadNoteAttachment::NAME),
        }
        let space_id = SpaceId::new(stored.space.id);
        match transfers::issue(
            &admission,
            super::KEY,
            Self::NAME,
            space_id,
            "downloads",
            &DownloadPayload {
                attachment_id: id.get(),
            },
        )
        .await
        {
            Ok(transfer) => Finished::Succeeded(DownloadLinkOutput {
                attachment: AttachmentReceipt::of(stored.info, admission.connection_id),
                url: transfer.url,
                token: transfer.token,
                expires_at: transfer.expires_at,
            }),
            Err(error) => failed(&error, DownloadNoteAttachment::NAME),
        }
    }
}

impl ToolCall for DownloadNoteAttachment {
    const NAME: &'static str = "download_note_attachment";
    const TITLE: &'static str = "Get a download link for a note attachment";
    const ACTION: &'static str = READ_ACTION;
    const NOTHING_DONE: &'static str = "No link was created.";

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Create a 10-minute download link for a note attachment. Every download checks your Space permission again and records an audit entry.",
            input_schema(
                &["id"],
                json!({ "id": { "type": "integer", "minimum": 1, "description": "The attachment id, from get_note." } }),
            ),
            output_schema(json!({
                "attachment": attachment_schema(),
                "download": {
                    "type": "object",
                    "required": ["url", "method", "headers", "expires_at"],
                    "properties": {
                        "url": { "type": "string" },
                        "method": { "type": "string" },
                        "headers": {
                            "type": "object",
                            "required": ["Authorization"],
                            "properties": { "Authorization": { "type": "string" } }
                        },
                        "expires_at": { "type": "string" }
                    }
                }
            })),
            ToolAnnotations::new()
                .read_only(true)
                .destructive(false)
                .idempotent(false)
                .open_world(false),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<AttachmentIdArguments>(raw, DOWNLOAD_ATTACHMENT_USAGE);
        let id = parsed
            .and_then(|parsed| AttachmentId::parse(parsed.id).ok_or(Rejected::Malformed(DOWNLOAD_ATTACHMENT_USAGE)));
        (claims, Self { id })
    }

    fn invalid(&self) -> String {
        let detail = self.id.as_ref().err().map(Rejected::explanation).unwrap_or_default();
        format!("OS didn't create a download link: {detail} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(output) => {
                let authorization = format!("Bearer {}", output.token);
                mcp::reply_ok(
                    format!(
                        "Download {} ({}) within {} minutes:\ncurl -fsSL -H {} -o {} {}",
                        output.attachment.filename,
                        format_bytes(output.attachment.size_bytes),
                        transfers::TICKET_TTL_MINUTES,
                        shell_quote(&format!("Authorization: {authorization}")),
                        shell_quote(&output.attachment.filename),
                        shell_quote(&output.url)
                    ),
                    json!({
                        "outcome": "link_ready",
                        "attachment": output.attachment,
                        "download": {
                            "url": output.url,
                            "method": "GET",
                            "headers": {
                                "Authorization": authorization
                            },
                            "expires_at": output.expires_at
                        }
                    }),
                )
            }
            Finished::Failed(failure) => attachment_failure_reply("not_downloaded", failure, Self::NOTHING_DONE),
        }
    }
}

const ATTACH_USAGE: &str = "attach_to_note takes note_id, filename, and exactly one of content_text or content_base64 (up to 1 MB), plus optional upload_key, purpose, and session.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttachArguments {
    note_id: i64,
    filename: String,
    #[serde(default, deserialize_with = "present")]
    content_text: Option<String>,
    #[serde(default, deserialize_with = "present")]
    content_base64: Option<String>,
    #[serde(default, deserialize_with = "present")]
    upload_key: Option<String>,
    #[serde(default, deserialize_with = "present")]
    purpose: Option<String>,
    #[serde(default, deserialize_with = "present")]
    session: Option<String>,
}

impl WithClaims for AttachArguments {
    fn claims(&self) -> (Option<&str>, Option<&str>) {
        (self.purpose.as_deref(), self.session.as_deref())
    }
}

struct ParsedInlineAttachment {
    note_id: NoteId,
    filename: FileName,
    bytes: Vec<u8>,
    upload_key: Option<UploadKey>,
}

pub struct AttachOutput {
    replayed: bool,
    attachment: AttachmentReceipt,
    space: SpaceRef,
}

pub struct AttachToNote {
    parsed: Result<ParsedInlineAttachment, Rejected>,
}

impl Attempt for AttachToNote {
    type Output = AttachOutput;

    fn is_valid(&self) -> bool {
        self.parsed.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let (Ok(parsed), Some(place)) = (self.parsed, InSpace::admitted(&admission)) else {
            return Finished::Failed(Failure::Internal);
        };
        let space = place.space().clone();
        let connection_id = admission.connection_id;
        match attachments::attach(
            &place,
            parsed.note_id,
            Incoming {
                name: parsed.filename,
                bytes: Bytes::Inline(parsed.bytes),
                upload_key: parsed.upload_key,
                check_module_on: false,
            },
        )
        .await
        {
            Ok(Attached::New(info)) => Finished::Succeeded(AttachOutput {
                replayed: false,
                attachment: AttachmentReceipt::of(info, connection_id),
                space,
            }),
            Ok(Attached::AlreadyAttached(info)) => Finished::Succeeded(AttachOutput {
                replayed: true,
                attachment: AttachmentReceipt::of(info, connection_id),
                space,
            }),
            Ok(Attached::NoteMissing) => Finished::Failed(Failure::NotFound),
            Ok(Attached::TooLarge { .. } | Attached::NoteFull | Attached::Expired) => {
                Finished::Failed(Failure::InvalidInput)
            }
            Ok(Attached::ModulePaused) => Finished::Failed(Failure::Internal),
            Err(error) => failed(&error, AttachToNote::NAME),
        }
    }
}

impl ToolCall for AttachToNote {
    const NAME: &'static str = "attach_to_note";
    const TITLE: &'static str = "Attach a small file to a note";
    const ACTION: &'static str = WRITE_ACTION;
    const NOTHING_DONE: &'static str = "Nothing was attached.";

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Attach a small file (up to 1 MB) inline to a note using content_text or content_base64. For larger files, call upload_to_note instead.",
            input_schema(
                &["note_id", "filename"],
                json!({
                    "note_id": { "type": "integer", "minimum": 1, "description": "The note's id." },
                    "filename": { "type": "string", "minLength": 1, "maxLength": attachments::FILENAME_MAX_CHARS, "description": "Filename to display and download as." },
                    "content_text": { "type": "string", "description": "UTF-8 file contents (mutually exclusive with content_base64)." },
                    "content_base64": { "type": "string", "description": "Standard base64 file contents (mutually exclusive with content_text)." },
                    "upload_key": { "type": "string", "minLength": 1, "maxLength": attachments::UPLOAD_KEY_MAX_CHARS, "description": "Optional idempotency key (letters, digits, _ or -)." }
                }),
            ),
            output_schema(json!({
                "attachment": attachment_schema(),
                "note": {
                    "type": "object",
                    "required": ["id", "space"],
                    "properties": { "id": { "type": "integer" }, "space": space_schema() }
                }
            })),
            ToolAnnotations::new()
                .read_only(false)
                .destructive(false)
                .idempotent(false)
                .open_world(false),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<AttachArguments>(raw, ATTACH_USAGE);
        let max_inline = attachments::effective_inline_max_bytes();
        let parsed = parsed.and_then(|parsed| {
            let note_id = NoteId::parse(parsed.note_id).ok_or(Rejected::Malformed(ATTACH_USAGE))?;
            let filename = parse_filename(&parsed.filename)?;
            let upload_key = match parsed.upload_key.as_deref() {
                None => None,
                Some(raw) => Some(UploadKey::parse(raw).ok_or(Rejected::Malformed(ATTACH_USAGE))?),
            };
            let bytes = match (parsed.content_text, parsed.content_base64) {
                (Some(text), None) => {
                    if text.len() > max_inline {
                        return Err(Rejected::Message(format!(
                            "content_text is larger than {} bytes, the most an inline MCP call can carry. Use upload_to_note for larger files.",
                            max_inline
                        )));
                    }
                    text.into_bytes()
                }
                (None, Some(encoded)) => {
                    let max_encoded = max_inline.div_ceil(3) * 4 + 4;
                    if encoded.len() > max_encoded {
                        return Err(Rejected::Message(format!(
                            "content_base64 decodes to more than {} bytes, the most an inline MCP call can carry. Use upload_to_note for larger files.",
                            max_inline
                        )));
                    }
                    let decoded = STANDARD
                        .decode(encoded.as_bytes())
                        .map_err(|_| Rejected::Message("content_base64 must be valid standard base64.".to_owned()))?;
                    if decoded.len() > max_inline {
                        return Err(Rejected::Message(format!(
                            "content_base64 decodes to more than {} bytes, the most an inline MCP call can carry. Use upload_to_note for larger files.",
                            max_inline
                        )));
                    }
                    decoded
                }
                _ => return Err(Rejected::Malformed(ATTACH_USAGE)),
            };
            Ok(ParsedInlineAttachment {
                note_id,
                filename,
                bytes,
                upload_key,
            })
        });
        (claims, Self { parsed })
    }

    fn invalid(&self) -> String {
        let detail = self
            .parsed
            .as_ref()
            .err()
            .map(Rejected::explanation)
            .unwrap_or_default();
        format!("OS didn't attach the file: {detail} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(output) => {
                let outcome = if output.replayed {
                    "already_attached"
                } else {
                    "attached"
                };
                mcp::reply_ok(
                    format!(
                        "Attached {} (attachment {}, {}) to note {} in {}.",
                        output.attachment.filename,
                        output.attachment.id.get(),
                        format_bytes(output.attachment.size_bytes),
                        output.attachment.note_id.get(),
                        output.space.name
                    ),
                    json!({
                        "outcome": outcome,
                        "attachment": output.attachment,
                        "note": {
                            "id": output.attachment.note_id,
                            "space": output.space
                        }
                    }),
                )
            }
            Finished::Failed(Failure::InvalidInput) => mcp::reply_error(
                format!(
                    "OS couldn't attach that file (it may exceed the size limit or the note's attachment cap). {}",
                    Self::NOTHING_DONE
                ),
                json!({ "outcome": "not_attached", "reason": Failure::InvalidInput.reason() }),
            ),
            Finished::Failed(failure) => failure_reply("not_attached", failure, Self::NOTHING_DONE),
        }
    }
}

const UPLOAD_USAGE: &str =
    "upload_to_note takes note_id and filename, plus optional size_bytes, upload_key, purpose, and session.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UploadArguments {
    note_id: i64,
    filename: String,
    #[serde(default, deserialize_with = "present")]
    size_bytes: Option<u64>,
    #[serde(default, deserialize_with = "present")]
    upload_key: Option<String>,
    #[serde(default, deserialize_with = "present")]
    purpose: Option<String>,
    #[serde(default, deserialize_with = "present")]
    session: Option<String>,
}

impl WithClaims for UploadArguments {
    fn claims(&self) -> (Option<&str>, Option<&str>) {
        (self.purpose.as_deref(), self.session.as_deref())
    }
}

struct ParsedUploadRequest {
    note_id: NoteId,
    filename: FileName,
    upload_key: UploadKey,
}

pub struct UploadLinkOutput {
    note_id: NoteId,
    space: SpaceRef,
    filename: String,
    url: String,
    token: String,
    expires_at: Timestamp,
    max_bytes: u64,
}

pub struct UploadToNote {
    parsed: Result<ParsedUploadRequest, Rejected>,
}

impl Attempt for UploadToNote {
    type Output = UploadLinkOutput;

    fn is_valid(&self) -> bool {
        self.parsed.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let (Ok(parsed), Some(place)) = (self.parsed, InSpace::admitted(&admission)) else {
            return Finished::Failed(Failure::Internal);
        };
        let exists = match place.note(parsed.note_id).use_write_connection().exists().await {
            Ok(exists) => exists,
            Err(error) => return failed(&error, UploadToNote::NAME),
        };
        if !exists {
            return Finished::Failed(Failure::NotFound);
        }
        let space_id = SpaceId::new(place.space().id);
        let payload = UploadPayload {
            note_id: parsed.note_id.get(),
            filename: parsed.filename.as_str().to_owned(),
            upload_key: parsed.upload_key.as_str().to_owned(),
        };
        match transfers::issue(&admission, super::KEY, Self::NAME, space_id, "uploads", &payload).await {
            Ok(transfer) => Finished::Succeeded(UploadLinkOutput {
                note_id: parsed.note_id,
                space: place.space().clone(),
                filename: parsed.filename.as_str().to_owned(),
                url: transfer.url,
                token: transfer.token,
                expires_at: transfer.expires_at,
                max_bytes: attachments::max_bytes(),
            }),
            Err(error) => failed(&error, UploadToNote::NAME),
        }
    }
}

impl ToolCall for UploadToNote {
    const NAME: &'static str = "upload_to_note";
    const TITLE: &'static str = "Get an upload link to attach a file to a note";
    const ACTION: &'static str = WRITE_ACTION;
    const NOTHING_DONE: &'static str = "No upload link was created.";

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Create a 10-minute multipart upload link to attach a file to a note from a shell (curl -F 'file=@...'). Retrying the same link is idempotent.",
            input_schema(
                &["note_id", "filename"],
                json!({
                    "note_id": { "type": "integer", "minimum": 1, "description": "The note's id." },
                    "filename": { "type": "string", "minLength": 1, "maxLength": attachments::FILENAME_MAX_CHARS, "description": "Filename to store and display." },
                    "size_bytes": { "type": "integer", "minimum": 0, "description": "Optional declared file size in bytes so OS can reject oversized files upfront." },
                    "upload_key": { "type": "string", "minLength": 1, "maxLength": attachments::UPLOAD_KEY_MAX_CHARS, "description": "Optional idempotency key (letters, digits, _ or -)." }
                }),
            ),
            output_schema(json!({
                "note": {
                    "type": "object",
                    "required": ["id", "space"],
                    "properties": { "id": { "type": "integer" }, "space": space_schema() }
                },
                "upload": {
                    "type": "object",
                    "required": ["url", "method", "headers", "field", "expires_at", "max_bytes"],
                    "properties": {
                        "url": { "type": "string" },
                        "method": { "type": "string" },
                        "headers": {
                            "type": "object",
                            "required": ["Authorization"],
                            "properties": { "Authorization": { "type": "string" } }
                        },
                        "field": { "type": "string" },
                        "expires_at": { "type": "string" },
                        "max_bytes": { "type": "integer" }
                    }
                }
            })),
            ToolAnnotations::new()
                .read_only(false)
                .destructive(false)
                .idempotent(false)
                .open_world(false),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<UploadArguments>(raw, UPLOAD_USAGE);
        let max_bytes = attachments::max_bytes();
        let parsed = parsed.and_then(|parsed| {
            let note_id = NoteId::parse(parsed.note_id).ok_or(Rejected::Malformed(UPLOAD_USAGE))?;
            let filename = parse_filename(&parsed.filename)?;
            if let Some(size) = parsed.size_bytes
                && size > max_bytes
            {
                return Err(Rejected::Message(format!(
                    "This file is {}; this OS accepts files up to {}.",
                    format_bytes(i64::try_from(size).unwrap_or(i64::MAX)),
                    format_bytes(i64::try_from(max_bytes).unwrap_or(i64::MAX))
                )));
            }
            let upload_key = match parsed.upload_key.as_deref() {
                Some(raw) => UploadKey::parse(raw).ok_or(Rejected::Malformed(UPLOAD_USAGE))?,
                None => UploadKey::parse(&Uuid::new_v4().simple().to_string())
                    .expect("uuid simple hex is a valid upload key"),
            };
            Ok(ParsedUploadRequest {
                note_id,
                filename,
                upload_key,
            })
        });
        (claims, Self { parsed })
    }

    fn invalid(&self) -> String {
        let detail = self
            .parsed
            .as_ref()
            .err()
            .map(Rejected::explanation)
            .unwrap_or_default();
        format!("OS didn't create an upload link: {detail} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(output) => {
                let authorization = format!("Bearer {}", output.token);
                mcp::reply_ok(
                    format!(
                        "Upload {} within {} minutes (up to {}):\ncurl -fsS -H {} -F {} {}",
                        output.filename,
                        transfers::TICKET_TTL_MINUTES,
                        format_bytes(i64::try_from(output.max_bytes).unwrap_or(i64::MAX)),
                        shell_quote(&format!("Authorization: {authorization}")),
                        shell_quote(&curl_form_file(&format!("./{}", output.filename))),
                        shell_quote(&output.url)
                    ),
                    json!({
                        "outcome": "upload_ready",
                        "note": {
                            "id": output.note_id,
                            "space": output.space
                        },
                        "upload": {
                            "url": output.url,
                            "method": "POST",
                            "headers": {
                                "Authorization": authorization
                            },
                            "field": "file",
                            "expires_at": output.expires_at,
                            "max_bytes": output.max_bytes
                        }
                    }),
                )
            }
            Finished::Failed(failure) => failure_reply("not_ready", failure, Self::NOTHING_DONE),
        }
    }
}

const REMOVE_ATTACHMENT_USAGE: &str =
    "remove_note_attachment takes a positive integer id, plus optional purpose and session.";

pub struct RemoveNoteAttachment {
    id: Result<AttachmentId, Rejected>,
}

impl Attempt for RemoveNoteAttachment {
    type Output = attachments::Removed;

    fn is_valid(&self) -> bool {
        self.id.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let (Ok(id), Some(place)) = (self.id, InSpace::admitted(&admission)) else {
            return Finished::Failed(Failure::Internal);
        };
        match attachments::remove(&place, id, None, false).await {
            Ok(RemovedOutcome::Done(removed)) => Finished::Succeeded(removed),
            Ok(RemovedOutcome::NotFound) => Finished::Failed(Failure::NotFound),
            Ok(RemovedOutcome::ModulePaused) => Finished::Failed(Failure::Internal),
            Err(error) => failed(&error, RemoveNoteAttachment::NAME),
        }
    }
}

impl ToolCall for RemoveNoteAttachment {
    const NAME: &'static str = "remove_note_attachment";
    const TITLE: &'static str = "Remove an attachment from a note";
    const ACTION: &'static str = WRITE_ACTION;
    const NOTHING_DONE: &'static str = "Nothing was removed.";

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Remove an attachment from a note permanently; it can't be restored.",
            input_schema(
                &["id"],
                json!({ "id": { "type": "integer", "minimum": 1, "description": "The attachment id, from get_note." } }),
            ),
            output_schema(json!({
                "attachment": {
                    "type": "object",
                    "required": ["id", "filename"],
                    "properties": { "id": { "type": "integer" }, "filename": { "type": "string" } }
                },
                "note": {
                    "type": "object",
                    "required": ["id", "space"],
                    "properties": { "id": { "type": "integer" }, "space": space_schema() }
                }
            })),
            ToolAnnotations::new()
                .read_only(false)
                .destructive(true)
                .idempotent(false)
                .open_world(false),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<AttachmentIdArguments>(raw, REMOVE_ATTACHMENT_USAGE);
        let id = parsed
            .and_then(|parsed| AttachmentId::parse(parsed.id).ok_or(Rejected::Malformed(REMOVE_ATTACHMENT_USAGE)));
        (claims, Self { id })
    }

    fn invalid(&self) -> String {
        let detail = self.id.as_ref().err().map(Rejected::explanation).unwrap_or_default();
        format!("OS didn't remove the attachment: {detail} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(removed) => mcp::reply_ok(
                format!(
                    "Removed {} (attachment {}) from note {} in {}.",
                    removed.filename,
                    removed.id.get(),
                    removed.note_id.get(),
                    removed.space.name
                ),
                json!({
                    "outcome": "removed",
                    "attachment": {
                        "id": removed.id,
                        "filename": removed.filename
                    },
                    "note": {
                        "id": removed.note_id,
                        "space": removed.space
                    }
                }),
            ),
            Finished::Failed(failure) => attachment_failure_reply("not_removed", failure, Self::NOTHING_DONE),
        }
    }
}

fn curl_form_file(path: &str) -> String {
    let escaped = path.replace('\\', "\\\\").replace('"', "\\\"");
    format!("file=@\"{escaped}\"")
}

fn parse_filename(raw: &str) -> Result<FileName, Rejected> {
    FileName::parse(raw).map_err(|error| match error {
        NameError::Empty => Rejected::Message("filename must not be empty or a dot segment.".to_owned()),
        NameError::TooLong => Rejected::Message(format!(
            "filename can be at most {} characters.",
            attachments::FILENAME_MAX_CHARS
        )),
    })
}
