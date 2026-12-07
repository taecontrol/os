use laravel::time::Timestamp;
use rmcp::model::{CallToolResult, JsonObject, Tool, ToolAnnotations};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use super::recall::{self, Continuation, Page, Ranking, Request, Searched};
use super::store::{self, Author, Draft, InSpace, Note, NoteId, Patch, SpaceRef, Summary, Within, Written};
use super::text::{self, Body, Problem, Tags, Terms, Title};
use crate::gate::{self, Admission, Attempt, Claims, EntryId, Failure, Finished};
use crate::mcp::{self, ToolCall};

const READ_ACTION: &str = "read notes";
const WRITE_ACTION: &str = "change notes";

#[derive(Clone, Debug, PartialEq, Eq)]
enum Rejected {
    Malformed(&'static str),
    Problem(Problem),
}

impl Rejected {
    fn explanation(&self) -> String {
        match self {
            Self::Malformed(usage) => (*usage).to_owned(),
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
pub struct FullNote {
    id: NoteId,
    space: SpaceRef,
    title: String,
    body: String,
    tags: Vec<String>,
    version: i64,
    created_at: Timestamp,
    updated_at: Timestamp,
    created_by: Writer,
    edited_by: Writer,
}

impl FullNote {
    fn of(note: Note, connection_id: i64) -> Self {
        Self {
            id: note.id,
            space: note.space,
            title: note.title,
            body: note.body,
            tags: note.tags,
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
        match store::get(&Within::admitted(&admission), id).await {
            Ok(Some(note)) => Finished::Succeeded(FullNote::of(note, admission.connection_id)),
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

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Read one of the user's notes in full: its title, Markdown body, tags, and version. Pass version as expected_version when you update or delete the note.",
            input_schema(
                &["id"],
                json!({ "id": { "type": "integer", "minimum": 1, "description": "The note's id, from search_notes." } }),
            ),
            output_schema(json!({ "note": note_schema("body") })),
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
            Finished::Succeeded(note) => mcp::reply_ok(
                format!(
                    "{} (id {}, {}, version {})\n\n{}",
                    note.title,
                    note.id.get(),
                    note.space.name,
                    note.version,
                    note.body
                ),
                json!({ "outcome": "found", "note": note }),
            ),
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
