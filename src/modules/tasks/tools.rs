use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use laravel::time::Timestamp;
use laravel::time::civil::Date;
use rmcp::model::{CallToolResult, JsonObject, Tool, ToolAnnotations};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use super::cycles::{Calendar, Cycle, Placement, Which};
use super::store::{
    self, Author, Closed, Cursor, Detail, Draft, Entry, EntryKind, NamedConnection, Owner, OwnerClaim, ParentRef,
    Patch, Place, Progress, Receipt, Rows, SpaceRef, StoredLink, Task, TaskId, Within, Written,
};
use super::text::{self, Line, Link, LinkKind, Paragraphs, Problem, Status};
use super::waiting::{self, Notified};
use crate::agents::Named;
use crate::gate::{self, Admission, Attempt, Claims, EntryId, Failure, Finished};
use crate::mcp::{self, ToolCall};
use crate::modules::notes::text::Terms;
use crate::names::Name;

const READ_ACTION: &str = "read tasks";
const WRITE_ACTION: &str = "change tasks";
const HISTORY_LIMIT_DEFAULT: u64 = 20;
const HISTORY_LIMIT_MAX: u64 = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Rejected {
    Malformed(&'static str),
    Problem(Problem),
    Message(&'static str),
}

impl Rejected {
    fn explanation(&self) -> String {
        match self {
            Self::Malformed(usage) | Self::Message(usage) => (*usage).to_owned(),
            Self::Problem(problem) => problem.explanation(),
        }
    }
}

impl From<Problem> for Rejected {
    fn from(problem: Problem) -> Self {
        Self::Problem(problem)
    }
}

fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

fn nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

trait WithClaims {
    fn claims(&self) -> (Option<&str>, Option<&str>);
}

macro_rules! with_claims {
    ($($name:ident),*) => {
        $(impl WithClaims for $name {
            fn claims(&self) -> (Option<&str>, Option<&str>) {
                (self.purpose.as_deref(), self.session.as_deref())
            }
        })*
    };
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

fn input_schema(required: &[&str], properties: Value) -> Arc<JsonObject> {
    let mut all = json!({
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
    });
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

fn output_schema(properties: Value) -> Arc<JsonObject> {
    let mut all = json!({ "outcome": { "type": "string" }, "reason": { "type": "string" } });
    if let (Value::Object(all), Value::Object(own)) = (&mut all, properties) {
        all.extend(own);
    }
    mcp::json_object(json!({ "type": "object", "required": ["outcome"], "properties": all }))
}

fn described(
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input: Arc<JsonObject>,
    output: Arc<JsonObject>,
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

fn writing(idempotent: bool) -> ToolAnnotations {
    ToolAnnotations::new()
        .read_only(false)
        .destructive(false)
        .idempotent(idempotent)
        .open_world(false)
}

fn failed<T>(error: &laravel::Error, tool: &str) -> Finished<T> {
    tracing::error!(%error, tool, "OS could not finish a tasks call");
    Finished::Failed(Failure::Internal)
}

fn space_schema() -> Value {
    json!({
        "type": "object",
        "required": ["id", "name"],
        "properties": { "id": { "type": "integer" }, "name": { "type": "string" } }
    })
}

fn owner_schema() -> Value {
    json!({
        "type": "object",
        "required": ["kind"],
        "properties": {
            "kind": { "type": "string", "enum": ["user", "agent"] },
            "name": { "type": "string" },
            "deleted": { "type": "boolean" }
        }
    })
}

fn task_schema() -> Value {
    json!({
        "type": "object",
        "required": ["id", "space", "title", "outcome", "owner", "status", "cycle", "cycle_starts_on", "version"],
        "properties": {
            "id": { "type": "integer" },
            "space": space_schema(),
            "title": { "type": "string" },
            "outcome": { "type": "string" },
            "owner": owner_schema(),
            "status": { "type": "string", "enum": ["to_do", "in_progress", "waiting_on_you", "done", "dropped"] },
            "cycle": { "type": "string", "enum": ["last", "this", "next", "closed"] },
            "cycle_starts_on": { "type": "string" },
            "due_on": { "type": ["string", "null"] },
            "closed_at": { "type": ["string", "null"] },
            "version": { "type": "integer" },
            "created_at": { "type": "string" },
            "updated_at": { "type": "string" },
            "parent_id": { "type": ["integer", "null"], "description": "The task this one is a subtask of, or null." },
            "subtask_progress": {
                "type": ["object", "null"],
                "description": "How many of this task's subtasks are done, out of all of them, dropped ones included. Null when it has none.",
                "properties": { "done": { "type": "integer" }, "total": { "type": "integer" } }
            }
        }
    })
}

fn receipt_schema() -> Value {
    json!({
        "type": "object",
        "required": ["id", "title", "space", "status", "version"],
        "properties": {
            "id": { "type": "integer" },
            "title": { "type": "string" },
            "space": space_schema(),
            "status": { "type": "string" },
            "version": { "type": "integer" }
        }
    })
}

fn link_input_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["kind", "url", "title"],
        "properties": {
            "kind": { "type": "string", "enum": ["pull_request", "issue", "ticket", "thread", "other"], "description": "pull_request or issue for GitHub, ticket for Jira, thread for a coding-agent thread, other for anything else." },
            "url": { "type": "string", "maxLength": text::URL_MAX_CHARS, "description": "An http or https address. OS only stores it and never opens it." },
            "title": { "type": "string", "maxLength": text::LINK_TITLE_MAX_CHARS, "description": "What the user sees, such as \"PR #212 · Task owners\"." }
        }
    })
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ShownOwner {
    User,
    Agent { name: String, deleted: bool },
}

impl ShownOwner {
    fn of(owner: Owner, names: &HashMap<i64, Named>) -> Self {
        match owner {
            Owner::User => Self::User,
            Owner::Agent(id) => names.get(&id).map_or(
                Self::Agent {
                    name: "an agent".to_owned(),
                    deleted: true,
                },
                |named| Self::Agent {
                    name: named.name.clone(),
                    deleted: named.deleted,
                },
            ),
        }
    }

    fn label(&self) -> String {
        match self {
            Self::User => "the user".to_owned(),
            Self::Agent { name, deleted: false } => name.clone(),
            Self::Agent { name, deleted: true } => format!("{name} (deleted)"),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct FoundTask {
    id: TaskId,
    space: SpaceRef,
    title: String,
    outcome: String,
    owner: ShownOwner,
    status: Status,
    cycle: Placement,
    cycle_starts_on: Date,
    due_on: Option<Date>,
    closed_at: Option<Timestamp>,
    version: i64,
    created_at: Timestamp,
    updated_at: Timestamp,
    parent_id: Option<TaskId>,
    subtask_progress: Option<Progress>,
}

impl FoundTask {
    fn of(task: Task, current: Cycle, names: &HashMap<i64, Named>, progress: &HashMap<TaskId, Progress>) -> Self {
        Self {
            subtask_progress: progress.get(&task.id).copied(),
            parent_id: task.parent,
            cycle: Placement::of(task.status.is_closed(), task.cycle_starts_on, current),
            owner: ShownOwner::of(task.owner, names),
            id: task.id,
            space: task.space,
            title: task.title,
            outcome: task.outcome,
            status: task.status,
            cycle_starts_on: task.cycle_starts_on,
            due_on: task.due_on,
            closed_at: task.closed_at,
            version: task.version,
            created_at: task.created_at,
            updated_at: task.updated_at,
        }
    }

    fn line(&self) -> String {
        let due = self.due_on.map(|due| format!(", due {due}")).unwrap_or_default();
        let parent = self
            .parent_id
            .map(|parent| format!(", subtask of {}", parent.get()))
            .unwrap_or_default();
        let subtasks = self
            .subtask_progress
            .map(|progress| format!(", {} of {} subtasks done", progress.done, progress.total))
            .unwrap_or_default();
        format!(
            "- {} (id {}, {}, {}, owner {}{due}{parent}{subtasks}, version {})",
            self.title,
            self.id.get(),
            self.space.name,
            self.status.label(),
            self.owner.label(),
            self.version
        )
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ShownAuthor {
    User,
    Agent {
        agent: Option<String>,
        agent_deleted: bool,
        connection: Option<String>,
    },
}

#[derive(Clone, Debug, Serialize)]
struct ShownEntry {
    kind: EntryKind,
    author: ShownAuthor,
    body: Option<String>,
    from_status: Option<Status>,
    to_status: Option<Status>,
    created_at: Timestamp,
}

#[derive(Clone, Debug, Serialize)]
pub struct FullTask {
    #[serde(flatten)]
    task: FoundTask,
    parent: Option<ParentRef>,
    subtasks: Vec<FoundTask>,
    links: Vec<StoredLink>,
    timeline: Vec<ShownEntry>,
}

async fn names_for(user_id: i64, tasks: &[&Task], entries: &[Entry]) -> laravel::Result<HashMap<i64, Named>> {
    store::owner_names(user_id, tasks, entries).await
}

fn shown_author(
    author: Author,
    agents: &HashMap<i64, Named>,
    connections: &HashMap<i64, NamedConnection>,
) -> ShownAuthor {
    match author {
        Author::User => ShownAuthor::User,
        Author::Connection {
            connection_id,
            agent_id,
        } => {
            let agent = agent_id.and_then(|id| agents.get(&id));
            ShownAuthor::Agent {
                agent: agent.map(|named| named.name.clone()),
                agent_deleted: agent.is_some_and(|named| named.deleted),
                connection: connections.get(&connection_id).map(|named| named.name.clone()),
            }
        }
    }
}

fn written<O>(written: Written<O>) -> Finished<Result<O, Refused>> {
    match written {
        Written::Done(value) => Finished::Succeeded(Ok(value)),
        Written::NotFound => Finished::Failed(Failure::NotFound),
        Written::VersionConflict | Written::QuestionChanged => Finished::Failed(Failure::VersionConflict),
        Written::Closed => Finished::Succeeded(Err(Refused::Closed)),
        Written::Leftover => Finished::Succeeded(Err(Refused::Leftover)),
        Written::NotLeftover => Finished::Succeeded(Err(Refused::NotLeftover)),
        Written::NotWaiting => Finished::Succeeded(Err(Refused::NotWaiting)),
        Written::UnknownOwner(names) => Finished::Succeeded(Err(Refused::UnknownOwner(names))),
        Written::ParentNotFound => Finished::Succeeded(Err(Refused::ParentNotFound)),
        Written::ParentClosed => Finished::Succeeded(Err(Refused::ParentClosed)),
        Written::ParentIsSubtask => Finished::Succeeded(Err(Refused::ParentIsSubtask)),
        Written::ParentLeftover => Finished::Succeeded(Err(Refused::ParentLeftover)),
        Written::OpenSubtasks(_) => Finished::Succeeded(Err(Refused::SubtasksOpen)),
        Written::MoveParent => Finished::Succeeded(Err(Refused::MoveParent)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    Closed,
    Leftover,
    NotLeftover,
    NotWaiting,
    UnknownOwner(Vec<String>),
    ParentNotFound,
    ParentClosed,
    ParentIsSubtask,
    ParentLeftover,
    SubtasksOpen,
    MoveParent,
}

fn refused_reply(refused: &Refused, nothing_done: &str) -> CallToolResult {
    let (reason, text) = match refused {
        Refused::Closed => (
            "task_closed",
            format!(
                "That task is closed, so its status and fields can't change. {nothing_done} You can still comment on it with comment_on_task."
            ),
        ),
        Refused::Leftover => (
            "task_from_last_cycle",
            format!(
                "That task is from last cycle. {nothing_done} First move it into this cycle with move_reason saying why, or drop it with status dropped and nothing else."
            ),
        ),
        Refused::NotLeftover => (
            "task_not_from_last_cycle",
            format!("move_reason only applies to a task from last cycle, and this one isn't. {nothing_done}"),
        ),
        Refused::NotWaiting => (
            "task_not_waiting",
            format!("That task isn't waiting on the user. {nothing_done}"),
        ),
        Refused::ParentNotFound => (
            "parent_not_found",
            format!(
                "OS couldn't find the parent task in this Space. {nothing_done} A subtask goes in its parent's Space; use list_tasks to find the parent's id and Space."
            ),
        ),
        Refused::ParentClosed => (
            "parent_closed",
            format!("The parent task is closed, so it can't get new subtasks. {nothing_done}"),
        ),
        Refused::ParentIsSubtask => (
            "parent_is_subtask",
            format!(
                "The parent is itself a subtask, and subtasks go one level deep. {nothing_done} Use the top-level task as the parent."
            ),
        ),
        Refused::ParentLeftover => (
            "parent_from_last_cycle",
            format!(
                "The parent task is from last cycle. {nothing_done} Move the parent into this cycle first, then add the subtask."
            ),
        ),
        Refused::SubtasksOpen => (
            "subtasks_open",
            format!(
                "That task still has open subtasks, so it can't be marked done or dropped yet. {nothing_done} Call get_task to see them, and close or drop each one first."
            ),
        ),
        Refused::MoveParent => (
            "move_its_parent",
            format!(
                "A subtask lives in its parent's cycle and can't be moved on its own. {nothing_done} Move the parent task with move_reason; its open subtasks move with it."
            ),
        ),
        Refused::UnknownOwner(names) if names.is_empty() => (
            "unknown_owner",
            format!(
                "owner_agent names none of the user's agents, and the user has no agents yet. {nothing_done} Use null to make the user the owner, or create an agent with create_agent."
            ),
        ),
        Refused::UnknownOwner(names) => (
            "unknown_owner",
            format!(
                "owner_agent names none of the user's agents. {nothing_done} Use one of these names: {}, or null to make the user the owner.",
                names.join(", ")
            ),
        ),
    };
    let mut structured = json!({ "outcome": "refused", "reason": reason });
    if let (Refused::UnknownOwner(names), Value::Object(fields)) = (refused, &mut structured) {
        fields.insert("valid_names".to_owned(), json!(names));
    }
    mcp::reply_error(text, structured)
}

fn failure_reply(outcome: &str, failure: Failure, nothing_done: &str) -> CallToolResult {
    let text = match failure {
        Failure::NotFound => format!(
            "OS couldn't find that task in the Spaces this call covers. {nothing_done} Use list_tasks or search_task_history to find task ids and their Spaces."
        ),
        Failure::VersionConflict => format!(
            "The task changed since you read it, so expected_version no longer matches. {nothing_done} Call get_task to read the current version, then try again."
        ),
        Failure::TimedOut => format!("OS took too long to answer. {nothing_done} Try again."),
        _ => format!("OS couldn't finish this right now. {nothing_done} Try again later."),
    };
    mcp::reply_error(text, json!({ "outcome": outcome, "reason": failure.reason() }))
}

const LIST_USAGE: &str = "list_tasks takes no arguments besides an optional space, purpose, and session.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListArguments {
    #[serde(default, deserialize_with = "present")]
    purpose: Option<String>,
    #[serde(default, deserialize_with = "present")]
    session: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Board {
    cycle: Cycle,
    from_last_cycle: Vec<FoundTask>,
    this_cycle: Vec<FoundTask>,
    next_cycle: Vec<FoundTask>,
}

pub struct ListTasks {
    valid: Result<(), Rejected>,
}

impl Attempt for ListTasks {
    type Output = Board;

    fn is_valid(&self) -> bool {
        self.valid.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let current = Calendar::configured().current(laravel::now().timestamp());
        let within = Within::admitted(&admission);
        let tasks = match store::open(&within).await {
            Ok(tasks) => tasks,
            Err(error) => return failed(&error, ListTasks::NAME),
        };
        let ids: Vec<TaskId> = tasks.iter().map(|task| task.id).collect();
        let listed: Vec<&Task> = tasks.iter().collect();
        let (names, progress) = match tokio::try_join!(
            names_for(within.user_id(), &listed, &[]),
            store::progress(&within, &ids)
        ) {
            Ok(found) => found,
            Err(error) => return failed(&error, ListTasks::NAME),
        };
        let mut board = Board {
            cycle: current,
            from_last_cycle: Vec::new(),
            this_cycle: Vec::new(),
            next_cycle: Vec::new(),
        };
        for task in tasks {
            let found = FoundTask::of(task, current, &names, &progress);
            match found.cycle {
                Placement::Last => board.from_last_cycle.push(found),
                Placement::Next => board.next_cycle.push(found),
                Placement::This | Placement::Closed => board.this_cycle.push(found),
            }
        }
        Finished::Succeeded(board)
    }
}

impl ToolCall for ListTasks {
    const NAME: &'static str = "list_tasks";
    const TITLE: &'static str = "List open tasks";
    const ACTION: &'static str = READ_ACTION;
    const NOTHING_DONE: &'static str = "Nothing was read.";
    const QUIET: bool = true;

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "List the user's open tasks, grouped into this cycle, next cycle, and tasks from last cycle that still need to be moved into this cycle or dropped. Each task has an owner (the user or one of the user's agents), a one-sentence outcome, a status, and a version to pass as expected_version to update_task. Closed tasks are in search_task_history.",
            input_schema(&[], json!({})),
            output_schema(json!({
                "cycle": { "type": "object", "required": ["starts_on", "ends_on"], "properties": { "starts_on": { "type": "string" }, "ends_on": { "type": "string" } } },
                "from_last_cycle": { "type": "array", "items": task_schema() },
                "this_cycle": { "type": "array", "items": task_schema() },
                "next_cycle": { "type": "array", "items": task_schema() }
            })),
            reading(),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<ListArguments>(raw, LIST_USAGE);
        (
            claims,
            Self {
                valid: parsed.map(|_| ()),
            },
        )
    }

    fn invalid(&self) -> String {
        format!("OS didn't list tasks: {LIST_USAGE} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(board) => {
                let mut text = format!("This cycle runs {} to {}.", board.cycle.starts_on, board.cycle.ends_on);
                for (heading, tasks) in [
                    ("From last cycle (move or drop each)", &board.from_last_cycle),
                    ("This cycle", &board.this_cycle),
                    ("Next cycle", &board.next_cycle),
                ] {
                    if tasks.is_empty() {
                        continue;
                    }
                    text.push_str(&format!("\n\n{heading}:\n"));
                    text.push_str(&tasks.iter().map(FoundTask::line).collect::<Vec<_>>().join("\n"));
                }
                if board.from_last_cycle.is_empty() && board.this_cycle.is_empty() && board.next_cycle.is_empty() {
                    text.push_str(" No open tasks.");
                }
                mcp::reply_ok(
                    text,
                    json!({
                        "outcome": "listed",
                        "cycle": board.cycle,
                        "from_last_cycle": board.from_last_cycle,
                        "this_cycle": board.this_cycle,
                        "next_cycle": board.next_cycle
                    }),
                )
            }
            Finished::Failed(failure) => failure_reply("not_listed", failure, Self::NOTHING_DONE),
        }
    }
}

const GET_USAGE: &str = "get_task takes a positive integer id, plus optional space, purpose, and session.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GetArguments {
    id: i64,
    #[serde(default, deserialize_with = "present")]
    purpose: Option<String>,
    #[serde(default, deserialize_with = "present")]
    session: Option<String>,
}

pub struct GetTask {
    id: Result<TaskId, Rejected>,
}

impl Attempt for GetTask {
    type Output = FullTask;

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
        let detail = match store::get(&within, id).await {
            Ok(Some(detail)) => detail,
            Ok(None) => return Finished::Failed(Failure::NotFound),
            Err(error) => return failed(&error, GetTask::NAME),
        };
        match full(within.user_id(), detail).await {
            Ok(task) => Finished::Succeeded(task),
            Err(error) => failed(&error, GetTask::NAME),
        }
    }
}

async fn full(user_id: i64, detail: Detail) -> laravel::Result<FullTask> {
    let current = Calendar::configured().current(laravel::now().timestamp());
    let authors: Vec<Author> = detail.entries.iter().map(|entry| entry.author).collect();
    let owned: Vec<&Task> = std::iter::once(&detail.task).chain(&detail.subtasks).collect();
    let (agents, connections) = tokio::try_join!(
        names_for(user_id, &owned, &detail.entries),
        store::connections_named(user_id, &authors)
    )?;
    let progress = store::Progress::of_subtasks(detail.task.id, &detail.subtasks);
    let none = HashMap::new();
    let subtasks = detail
        .subtasks
        .into_iter()
        .map(|task| FoundTask::of(task, current, &agents, &none))
        .collect();
    let timeline = detail
        .entries
        .into_iter()
        .map(|entry| ShownEntry {
            kind: entry.kind,
            author: shown_author(entry.author, &agents, &connections),
            body: entry.body,
            from_status: entry.from,
            to_status: entry.to,
            created_at: entry.created_at,
        })
        .collect();
    Ok(FullTask {
        task: FoundTask::of(detail.task, current, &agents, &progress),
        parent: detail.parent,
        subtasks,
        links: detail.links,
        timeline,
    })
}

impl ToolCall for GetTask {
    const NAME: &'static str = "get_task";
    const TITLE: &'static str = "Get a task";
    const ACTION: &'static str = READ_ACTION;
    const NOTHING_DONE: &'static str = "Nothing was read.";
    const QUIET: bool = true;

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Read one of the user's tasks in full: its outcome, owner, status, cycle, due date, links, and timeline of comments and changes, oldest first. Pass version as expected_version to update_task.",
            input_schema(
                &["id"],
                json!({ "id": { "type": "integer", "minimum": 1, "description": "The task's id, from list_tasks or search_task_history." } }),
            ),
            output_schema(json!({ "task": task_schema() })),
            reading(),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<GetArguments>(raw, GET_USAGE);
        let id = parsed.and_then(|parsed| TaskId::parse(parsed.id).ok_or(Rejected::Malformed(GET_USAGE)));
        (claims, Self { id })
    }

    fn invalid(&self) -> String {
        let detail = self.id.as_ref().err().map(Rejected::explanation).unwrap_or_default();
        format!("OS didn't read the task: {detail} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(full) => {
                let task = &full.task;
                let mut text = format!(
                    "{} (id {}, {}, version {})\nOutcome: {}\nOwner: {}\nStatus: {}, {}",
                    task.title,
                    task.id.get(),
                    task.space.name,
                    task.version,
                    task.outcome,
                    task.owner.label(),
                    task.status.label(),
                    task.cycle.label()
                );
                if let Some(due) = task.due_on {
                    text.push_str(&format!("\nDue: {due}"));
                }
                if let Some(parent) = &full.parent {
                    text.push_str(&format!("\nSubtask of: {} (id {})", parent.title, parent.id));
                }
                if let Some(progress) = task.subtask_progress {
                    text.push_str(&format!("\nSubtasks: {} of {} done", progress.done, progress.total));
                    for subtask in &full.subtasks {
                        text.push_str(&format!("\n{}", subtask.line()));
                    }
                }
                for link in &full.links {
                    text.push_str(&format!("\nLink: {} <{}>", link.title, link.url));
                }
                text.push_str(&format!("\nTimeline: {} entries", full.timeline.len()));
                for entry in &full.timeline {
                    if let Some(body) = &entry.body {
                        text.push_str(&format!("\n- {}: {body}", entry_label(entry)));
                    } else {
                        text.push_str(&format!("\n- {}", entry_label(entry)));
                    }
                }
                mcp::reply_ok(text, json!({ "outcome": "found", "task": full }))
            }
            Finished::Failed(failure) => failure_reply("not_found", failure, Self::NOTHING_DONE),
        }
    }
}

fn entry_label(entry: &ShownEntry) -> String {
    let who = match &entry.author {
        ShownAuthor::User => "The user".to_owned(),
        ShownAuthor::Agent {
            agent: Some(agent),
            agent_deleted: true,
            ..
        } => format!("{agent} (deleted)"),
        ShownAuthor::Agent { agent: Some(agent), .. } => agent.clone(),
        ShownAuthor::Agent {
            agent: None,
            connection: Some(connection),
            ..
        } => connection.clone(),
        ShownAuthor::Agent {
            agent: None,
            connection: None,
            ..
        } => "An agent".to_owned(),
    };
    let what = match (entry.kind, entry.to_status) {
        (EntryKind::Created, _) => "created the task".to_owned(),
        (EntryKind::Comment, _) => "commented".to_owned(),
        (EntryKind::Status, Some(to)) => format!("set the status to {}", to.label()),
        (EntryKind::Status, None) => "changed the status".to_owned(),
        (EntryKind::Moved, _) => "moved it into this cycle".to_owned(),
        (EntryKind::Edited, _) => "changed".to_owned(),
        (EntryKind::Linked, _) => "added links".to_owned(),
    };
    format!("{} {what} ({})", who, entry.created_at)
}

const HISTORY_USAGE: &str = "search_task_history takes an optional query (1 to 200 characters), limit (1 to 50), cursor (from next_cursor), space, purpose, and session.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryArguments {
    #[serde(default, deserialize_with = "present")]
    query: Option<String>,
    #[serde(default, deserialize_with = "present")]
    limit: Option<u64>,
    #[serde(default, deserialize_with = "present")]
    cursor: Option<String>,
    #[serde(default, deserialize_with = "present")]
    purpose: Option<String>,
    #[serde(default, deserialize_with = "present")]
    session: Option<String>,
}

pub struct HistoryRequest {
    terms: Terms,
    limit: u64,
    cursor: Option<Cursor>,
}

#[derive(Clone, Debug, Serialize)]
pub struct HistoryPage {
    tasks: Vec<FoundTask>,
    next_cursor: Option<Cursor>,
}

pub struct SearchTaskHistory {
    request: Result<HistoryRequest, Rejected>,
}

impl Attempt for SearchTaskHistory {
    type Output = HistoryPage;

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
        let within = Within::admitted(&admission);
        let current = Calendar::configured().current(laravel::now().timestamp());
        let Closed { tasks, next } =
            match store::closed(&within, Rows::All, &request.terms, request.cursor, request.limit).await {
                Ok(closed) => closed,
                Err(error) => return failed(&error, SearchTaskHistory::NAME),
            };
        let ids: Vec<TaskId> = tasks.iter().map(|task| task.id).collect();
        let listed: Vec<&Task> = tasks.iter().collect();
        let (names, progress) = match tokio::try_join!(
            names_for(within.user_id(), &listed, &[]),
            store::progress(&within, &ids)
        ) {
            Ok(found) => found,
            Err(error) => return failed(&error, SearchTaskHistory::NAME),
        };
        Finished::Succeeded(HistoryPage {
            tasks: tasks
                .into_iter()
                .map(|task| FoundTask::of(task, current, &names, &progress))
                .collect(),
            next_cursor: next,
        })
    }
}

impl ToolCall for SearchTaskHistory {
    const NAME: &'static str = "search_task_history";
    const TITLE: &'static str = "Search task history";
    const ACTION: &'static str = READ_ACTION;
    const NOTHING_DONE: &'static str = "Nothing was read.";
    const QUIET: bool = true;

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Search the user's closed tasks, the ones marked done or dropped, most recently closed first. query matches words in a task's title or outcome, its owner's name, or its Space's name. Pass next_cursor back as cursor, with the same query, for the next page.",
            input_schema(
                &[],
                json!({
                    "query": { "type": "string", "minLength": 1, "maxLength": 200, "description": "Optional. Words that must each appear in the title, outcome, owner, or Space." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": HISTORY_LIMIT_MAX, "description": "Optional. Defaults to 20." },
                    "cursor": { "type": "string", "description": "Optional. The next_cursor from the previous page." }
                }),
            ),
            output_schema(json!({
                "tasks": { "type": "array", "items": task_schema() },
                "next_cursor": { "type": ["string", "null"] }
            })),
            reading(),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<HistoryArguments>(raw, HISTORY_USAGE);
        let request = parsed.and_then(|parsed| {
            let terms = match parsed.query.as_deref() {
                None => Terms::default(),
                Some(raw) => Terms::parse(raw).map_err(|_| Rejected::Malformed(HISTORY_USAGE))?,
            };
            let limit = parsed.limit.unwrap_or(HISTORY_LIMIT_DEFAULT);
            if !(1..=HISTORY_LIMIT_MAX).contains(&limit) {
                return Err(Rejected::Malformed(HISTORY_USAGE));
            }
            let cursor = match parsed.cursor.as_deref() {
                None => None,
                Some(raw) => Some(Cursor::parse(raw).ok_or(Rejected::Malformed(HISTORY_USAGE))?),
            };
            Ok(HistoryRequest { terms, limit, cursor })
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
        format!("OS didn't search task history: {detail} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(page) => {
                let mut text = if page.tasks.is_empty() {
                    "No closed tasks match.".to_owned()
                } else {
                    format!(
                        "Closed tasks, most recent first:\n{}",
                        page.tasks.iter().map(FoundTask::line).collect::<Vec<_>>().join("\n")
                    )
                };
                if page.next_cursor.is_some() {
                    text.push_str("\nMore tasks match. Pass next_cursor as cursor to see them.");
                }
                mcp::reply_ok(
                    text,
                    json!({ "outcome": "found", "tasks": page.tasks, "next_cursor": page.next_cursor }),
                )
            }
            Finished::Failed(failure) => failure_reply("not_searched", failure, Self::NOTHING_DONE),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkArgument {
    kind: LinkKind,
    url: String,
    title: String,
}

impl<'de> Deserialize<'de> for LinkKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::of(&raw).ok_or_else(|| serde::de::Error::custom("unknown link kind"))
    }
}

fn links(raw: Option<Vec<LinkArgument>>) -> Result<Vec<Link>, Rejected> {
    let raw = raw.unwrap_or_default();
    if raw.len() > text::LINKS_MAX {
        return Err(Problem::TooManyLinks.into());
    }
    raw.iter()
        .map(|link| Link::parse(link.kind, &link.url, &link.title).map_err(Rejected::from))
        .collect()
}

fn owner_claim(raw: Option<&str>) -> Result<OwnerClaim, Rejected> {
    match raw {
        None => Ok(OwnerClaim::User),
        Some(name) => Name::parse(name).map(OwnerClaim::Agent).map_err(|_| {
            Rejected::Message("owner_agent must be the name of one of the user's agents, or null for the user.")
        }),
    }
}

fn due(raw: Option<&str>) -> Result<Option<Date>, Rejected> {
    raw.map(text::due_on).transpose().map_err(Rejected::from)
}

const CREATE_USAGE: &str = "create_task takes a space, a title (1 to 200 characters on one line), an outcome (one sentence of up to 300 characters), owner_agent (an agent's name, or null for the user), and optional parent (the id of a top-level task in the same Space, to make this a subtask), cycle (this or next, not with parent), due_on (YYYY-MM-DD), links (up to 10, each with a kind, an http or https url, and a title), purpose, and session.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateArguments {
    #[serde(default, deserialize_with = "present")]
    parent: Option<i64>,
    title: String,
    outcome: String,
    #[serde(deserialize_with = "nullable")]
    owner_agent: Option<String>,
    #[serde(default, deserialize_with = "present")]
    cycle: Option<String>,
    #[serde(default, deserialize_with = "present")]
    due_on: Option<String>,
    #[serde(default, deserialize_with = "present")]
    links: Option<Vec<LinkArgument>>,
    #[serde(default, deserialize_with = "present")]
    purpose: Option<String>,
    #[serde(default, deserialize_with = "present")]
    session: Option<String>,
}

with_claims!(
    ListArguments,
    GetArguments,
    HistoryArguments,
    CreateArguments,
    UpdateArguments,
    CommentArguments
);

fn parse_create(parsed: CreateArguments) -> Result<Draft, Rejected> {
    let cycle = match parsed.cycle.as_deref() {
        None | Some("this") => Which::This,
        Some("next") => Which::Next,
        Some(_) => return Err(Rejected::Message("cycle must be this or next.")),
    };
    let parent = match parsed.parent {
        None => None,
        Some(_) if parsed.cycle.is_some() => {
            return Err(Rejected::Message(
                "Leave out cycle when you send parent: a subtask lives in its parent's cycle.",
            ));
        }
        Some(raw) => Some(TaskId::parse(raw).ok_or(Rejected::Message("parent must be a positive task id."))?),
    };
    Ok(Draft {
        parent,
        title: Line::title(&parsed.title)?,
        outcome: Line::outcome(&parsed.outcome)?,
        owner: owner_claim(parsed.owner_agent.as_deref())?,
        cycle,
        due_on: due(parsed.due_on.as_deref())?,
        links: links(parsed.links)?,
    })
}

pub struct CreateTask {
    draft: Result<Draft, Rejected>,
}

impl Attempt for CreateTask {
    type Output = Result<Receipt, Refused>;

    fn declined(output: &Self::Output) -> Option<Failure> {
        output.as_ref().err().map(|_| Failure::InvalidInput)
    }

    fn is_valid(&self) -> bool {
        self.draft.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let (Ok(draft), Some(place)) = (self.draft, Place::admitted(&admission)) else {
            return Finished::Failed(Failure::Internal);
        };
        let calendar = Calendar::configured();
        let now = laravel::now().timestamp();
        let cycle = calendar.pick(now, draft.cycle);
        match store::create(&place, &draft, cycle, calendar.current(now)).await {
            Ok(saved) => written(saved),
            Err(error) => failed(&error, CreateTask::NAME),
        }
    }
}

impl ToolCall for CreateTask {
    const NAME: &'static str = "create_task";
    const TITLE: &'static str = "Create a task";
    const ACTION: &'static str = WRITE_ACTION;
    const NOTHING_DONE: &'static str = "Nothing was saved.";

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Create a task for the user in a Space, as agreed with the user. Every task needs a short title, an outcome (one sentence saying what is true once it's done), and an owner: one of the user's agents by name, or null when the user owns it. A task belongs to this cycle or the next one; there is no backlog. Pass parent to split a task into subtasks, each with its own owner and outcome; the parent can't be marked done or dropped while one is open. Links to GitHub, Jira, or a coding-agent thread are only references. Calling this twice creates two tasks.",
            input_schema(
                &["title", "outcome", "owner_agent"],
                json!({
                    "title": { "type": "string", "minLength": 1, "maxLength": text::TITLE_MAX_CHARS, "description": "A short title on one line." },
                    "outcome": { "type": "string", "minLength": 1, "maxLength": text::OUTCOME_MAX_CHARS, "description": "One sentence saying what is true once the task is done." },
                    "owner_agent": { "type": ["string", "null"], "description": "The name of the agent who owns the task, from list_agents, or null when the user owns it." },
                    "parent": { "type": "integer", "minimum": 1, "description": "Optional. The id of an open top-level task in the same Space; the new task becomes its subtask and lives in its cycle. Subtasks go one level deep. Adding one changes the parent's version." },
                    "cycle": { "type": "string", "enum": ["this", "next"], "description": "Optional. The cycle the task belongs to. Defaults to this. Leave it out with parent." },
                    "due_on": { "type": "string", "description": "Optional. A date like 2026-12-18, such as a post's publish date." },
                    "links": { "type": "array", "maxItems": text::LINKS_MAX, "items": link_input_schema() }
                }),
            ),
            output_schema(json!({ "task": receipt_schema() })),
            writing(false),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<CreateArguments>(raw, CREATE_USAGE);
        (
            claims,
            Self {
                draft: parsed.and_then(parse_create),
            },
        )
    }

    fn invalid(&self) -> String {
        let detail = self.draft.as_ref().err().map(Rejected::explanation).unwrap_or_default();
        format!("OS didn't create the task: {detail} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(Ok(receipt)) => mcp::reply_ok(
                format!(
                    "Created the task (id {}, {}, version {}).",
                    receipt.id.get(),
                    receipt.space.name,
                    receipt.version
                ),
                json!({ "outcome": "created", "task": receipt }),
            ),
            Finished::Succeeded(Err(refused)) => refused_reply(&refused, Self::NOTHING_DONE),
            Finished::Failed(failure) => failure_reply("not_created", failure, Self::NOTHING_DONE),
        }
    }
}

const UPDATE_USAGE: &str = "update_task takes a space, a task id, expected_version, and at least one of status (to_do, in_progress, waiting_on_you with a question, done, dropped), title, outcome, owner_agent (a name or null), due_on (YYYY-MM-DD or null), add_links, or move_reason, plus optional purpose and session.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateArguments {
    id: i64,
    expected_version: i64,
    #[serde(default, deserialize_with = "present")]
    status: Option<String>,
    #[serde(default, deserialize_with = "present")]
    title: Option<String>,
    #[serde(default, deserialize_with = "present")]
    outcome: Option<String>,
    #[serde(default, deserialize_with = "present")]
    owner_agent: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    due_on: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    add_links: Option<Vec<LinkArgument>>,
    #[serde(default, deserialize_with = "present")]
    move_reason: Option<String>,
    #[serde(default, deserialize_with = "present")]
    question: Option<String>,
    #[serde(default, deserialize_with = "present")]
    purpose: Option<String>,
    #[serde(default, deserialize_with = "present")]
    session: Option<String>,
}

pub struct Change {
    id: TaskId,
    expected_version: i64,
    patch: Patch,
}

fn parse_update(parsed: UpdateArguments) -> Result<Change, Rejected> {
    let id = TaskId::parse(parsed.id).ok_or(Rejected::Malformed(UPDATE_USAGE))?;
    if parsed.expected_version < 1 {
        return Err(Rejected::Malformed(UPDATE_USAGE));
    }
    let status = match parsed.status.as_deref() {
        None => None,
        Some(raw) => match Status::of(raw) {
            Some(status) => Some(status),
            None => {
                return Err(Rejected::Message(
                    "status must be to_do, in_progress, waiting_on_you, done, or dropped.",
                ));
            }
        },
    };
    let question = parsed.question.as_deref().map(Paragraphs::question).transpose()?;
    if (status == Some(Status::WaitingOnYou)) != question.is_some() {
        return Err(Rejected::Message(
            "Set status waiting_on_you together with a question for the user, and send a question only with that status.",
        ));
    }
    let patch = Patch {
        status,
        title: parsed.title.as_deref().map(Line::title).transpose()?,
        outcome: parsed.outcome.as_deref().map(Line::outcome).transpose()?,
        owner: parsed
            .owner_agent
            .map(|owner| owner_claim(owner.as_deref()))
            .transpose()?,
        due_on: parsed.due_on.map(|due_on| due(due_on.as_deref())).transpose()?,
        add_links: links(parsed.add_links)?,
        move_reason: parsed.move_reason.as_deref().map(Paragraphs::reason).transpose()?,
        question,
    };
    if patch.is_empty() {
        return Err(Rejected::Malformed(UPDATE_USAGE));
    }
    Ok(Change {
        id,
        expected_version: parsed.expected_version,
        patch,
    })
}

pub struct UpdateTask {
    change: Result<Change, Rejected>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Updated {
    task: Receipt,
    #[serde(skip_serializing_if = "Option::is_none")]
    notified: Option<Notified>,
}

impl Attempt for UpdateTask {
    type Output = Result<Updated, Refused>;

    fn declined(output: &Self::Output) -> Option<Failure> {
        output.as_ref().err().map(|_| Failure::InvalidInput)
    }

    fn is_valid(&self) -> bool {
        self.change.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let (Ok(change), Some(place)) = (self.change, Place::admitted(&admission)) else {
            return Finished::Failed(Failure::Internal);
        };
        let started = Instant::now();
        let current = Calendar::configured().current(laravel::now().timestamp());
        let saved = match store::update(&place, change.id, change.expected_version, &change.patch, current).await {
            Ok(saved) => saved,
            Err(error) => return failed(&error, UpdateTask::NAME),
        };
        let receipt = match written(saved) {
            Finished::Succeeded(Ok(receipt)) => receipt,
            Finished::Succeeded(Err(refused)) => return Finished::Succeeded(Err(refused)),
            Finished::Failed(failure) => return Finished::Failed(failure),
        };
        let notified = if receipt.asked {
            Some(waiting::alert(&admission, &receipt, started).await)
        } else {
            None
        };
        Finished::Succeeded(Ok(Updated {
            task: receipt,
            notified,
        }))
    }
}

impl ToolCall for UpdateTask {
    const NAME: &'static str = "update_task";
    const TITLE: &'static str = "Update a task";
    const ACTION: &'static str = WRITE_ACTION;
    const NOTHING_DONE: &'static str = "Nothing was changed.";

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Change one of the user's tasks: its status, title, outcome, owner, due date, or links. Every change lands in the task's timeline. Marking it done or dropped closes it and moves it to the history. A task from last cycle must first be moved into this cycle with move_reason saying why, or dropped with status dropped and nothing else; open tasks never move by themselves. A closed task can't change.",
            input_schema(
                &["id", "expected_version"],
                json!({
                    "id": { "type": "integer", "minimum": 1, "description": "The task's id." },
                    "expected_version": { "type": "integer", "minimum": 1, "description": "The version you last read. OS refuses the change if the task changed since." },
                    "status": { "type": "string", "enum": ["to_do", "in_progress", "waiting_on_you", "done", "dropped"], "description": "waiting_on_you asks the user something you can't go on without; send it with question. OS pushes a notification to the user's phone." },
                    "question": { "type": "string", "minLength": 1, "maxLength": text::QUESTION_MAX_CHARS, "description": "Only with status waiting_on_you: what you need from the user, answerable on its own." },
                    "title": { "type": "string", "minLength": 1, "maxLength": text::TITLE_MAX_CHARS },
                    "outcome": { "type": "string", "minLength": 1, "maxLength": text::OUTCOME_MAX_CHARS },
                    "owner_agent": { "type": ["string", "null"], "description": "An agent's name, or null to make the user the owner." },
                    "due_on": { "type": ["string", "null"], "description": "A date like 2026-12-18, or null to clear it." },
                    "add_links": { "type": "array", "maxItems": text::LINKS_MAX, "items": link_input_schema() },
                    "move_reason": { "type": "string", "minLength": 1, "maxLength": text::REASON_MAX_CHARS, "description": "Only for a task from last cycle: why it moves into this cycle." }
                }),
            ),
            output_schema(json!({
                "task": receipt_schema(),
                "notified": { "type": "string", "enum": ["sent", "no_phones", "not_configured", "unconfirmed", "unreachable"] }
            })),
            writing(false).open_world(true),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<UpdateArguments>(raw, UPDATE_USAGE);
        (
            claims,
            Self {
                change: parsed.and_then(parse_update),
            },
        )
    }

    fn invalid(&self) -> String {
        let detail = self
            .change
            .as_ref()
            .err()
            .map(Rejected::explanation)
            .unwrap_or_default();
        format!("OS didn't update the task: {detail} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(Ok(updated)) => {
                let mut text = format!(
                    "Updated the task (id {}, {}, now version {}).",
                    updated.task.id.get(),
                    updated.task.status.label(),
                    updated.task.version
                );
                if let Some(notified) = updated.notified {
                    text.push(' ');
                    text.push_str(notified.sentence());
                }
                let mut structured = json!({ "outcome": "updated", "task": updated.task });
                if let (Some(notified), Value::Object(fields)) = (updated.notified, &mut structured) {
                    fields.insert("notified".to_owned(), json!(notified));
                }
                mcp::reply_ok(text, structured)
            }
            Finished::Succeeded(Err(refused)) => refused_reply(&refused, Self::NOTHING_DONE),
            Finished::Failed(failure) => failure_reply("not_updated", failure, Self::NOTHING_DONE),
        }
    }
}

const COMMENT_USAGE: &str =
    "comment_on_task takes a space, a task id, and a body (up to 4000 characters), plus optional purpose and session.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommentArguments {
    id: i64,
    body: String,
    #[serde(default, deserialize_with = "present")]
    purpose: Option<String>,
    #[serde(default, deserialize_with = "present")]
    session: Option<String>,
}

pub struct CommentOnTask {
    comment: Result<(TaskId, Paragraphs), Rejected>,
}

impl Attempt for CommentOnTask {
    type Output = Receipt;

    fn is_valid(&self) -> bool {
        self.comment.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let (Ok((id, body)), Some(place)) = (self.comment, Place::admitted(&admission)) else {
            return Finished::Failed(Failure::Internal);
        };
        match store::comment(&place, id, &body).await {
            Ok(Written::Done(receipt)) => Finished::Succeeded(receipt),
            Ok(_) => Finished::Failed(Failure::NotFound),
            Err(error) => failed(&error, CommentOnTask::NAME),
        }
    }
}

impl ToolCall for CommentOnTask {
    const NAME: &'static str = "comment_on_task";
    const TITLE: &'static str = "Comment on a task";
    const ACTION: &'static str = WRITE_ACTION;
    const NOTHING_DONE: &'static str = "Nothing was saved.";

    fn describe() -> Tool {
        described(
            Self::NAME,
            Self::TITLE,
            "Add a comment to one of the user's tasks, open or closed. Comments stay in the task's timeline, and nobody can edit or delete them. Calling this twice adds two comments.",
            input_schema(
                &["id", "body"],
                json!({
                    "id": { "type": "integer", "minimum": 1, "description": "The task's id." },
                    "body": { "type": "string", "minLength": 1, "maxLength": text::COMMENT_MAX_CHARS, "description": "Plain text. Line breaks are kept." }
                }),
            ),
            output_schema(json!({ "task": receipt_schema() })),
            writing(false),
        )
    }

    fn parse(raw: JsonObject) -> (Claims, Self) {
        let (claims, parsed) = arguments::<CommentArguments>(raw, COMMENT_USAGE);
        let comment = parsed.and_then(|parsed| {
            let id = TaskId::parse(parsed.id).ok_or(Rejected::Malformed(COMMENT_USAGE))?;
            Ok((id, Paragraphs::comment(&parsed.body)?))
        });
        (claims, Self { comment })
    }

    fn invalid(&self) -> String {
        let detail = self
            .comment
            .as_ref()
            .err()
            .map(Rejected::explanation)
            .unwrap_or_default();
        format!("OS didn't save the comment: {detail} {}", Self::NOTHING_DONE)
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(receipt) => mcp::reply_ok(
                format!("Added the comment to task {}.", receipt.id.get()),
                json!({ "outcome": "commented", "task": receipt }),
            ),
            Finished::Failed(failure) => failure_reply("not_commented", failure, Self::NOTHING_DONE),
        }
    }
}
