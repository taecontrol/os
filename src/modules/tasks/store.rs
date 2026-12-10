use std::collections::{HashMap, HashSet};
use std::fmt;

use laravel::db::{self, Builder, col, values};
use laravel::model::create;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::{Serialize, Serializer};

use super::cycles::{Calendar, Cycle, Which};
use super::text::{Line, Link, LinkKind, Paragraphs, Status};
use crate::agents::{self, AgentRef};
use crate::config::database::reserve_sqlite_writer;
use crate::events::{self, TasksUpdated};
use crate::gate::Admission;
use crate::models::{Connection, Liveness, Notification, User};
use crate::modules::notes::text::{self as search_text, Terms};
use crate::names::Name;

const TASK_COLUMNS: [&str; 15] = [
    "tasks.id",
    "tasks.parent_id",
    "tasks.space_id",
    "tasks.title",
    "tasks.outcome",
    "tasks.owner_agent_id",
    "tasks.status",
    "tasks.cycle_starts_on",
    "tasks.due_on",
    "tasks.closed_at",
    "tasks.version",
    "tasks.created_by_connection_id",
    "tasks.created_at",
    "tasks.updated_at",
    "spaces.name as space_name",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct TaskId(i64);

impl TaskId {
    pub fn parse(id: i64) -> Option<Self> {
        (id > 0).then_some(Self(id))
    }

    pub const fn get(self) -> i64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SpaceRef {
    pub id: i64,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    User,
    Agent(i64),
}

impl Owner {
    const fn of(agent_id: Option<i64>) -> Self {
        match agent_id {
            Some(id) => Self::Agent(id),
            None => Self::User,
        }
    }

    const fn agent_id(self) -> Option<i64> {
        match self {
            Self::User => None,
            Self::Agent(id) => Some(id),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnerClaim {
    User,
    Agent(Name),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Author {
    User,
    Connection { connection_id: i64, agent_id: Option<i64> },
}

impl Author {
    const fn of(connection_id: Option<i64>, agent_id: Option<i64>) -> Self {
        match connection_id {
            Some(connection_id) => Self::Connection {
                connection_id,
                agent_id,
            },
            None => Self::User,
        }
    }

    pub const fn connection_id(self) -> Option<i64> {
        match self {
            Self::User => None,
            Self::Connection { connection_id, .. } => Some(connection_id),
        }
    }

    pub const fn agent_id(self) -> Option<i64> {
        match self {
            Self::User => None,
            Self::Connection { agent_id, .. } => agent_id,
        }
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

    pub const fn user_id(&self) -> i64 {
        self.user_id
    }

    fn tasks(&self) -> Builder {
        db::table("tasks")
            .use_write_connection()
            .join(
                "spaces",
                col("spaces.user_id").eq(col("tasks.user_id")) & col("spaces.id").eq(col("tasks.space_id")),
            )
            .filter(col("tasks.user_id").eq(self.user_id))
            .when_some(self.spaces.clone(), |query, spaces| {
                query.filter(col("tasks.space_id").is_in(spaces))
            })
    }
}

#[derive(Clone, Debug, db::FromRow)]
struct OwnedRow {
    id: i64,
    name: String,
}

pub struct Place {
    user_id: i64,
    space: SpaceRef,
    author: Author,
    audit_entry: Option<i64>,
}

impl Place {
    pub fn admitted(admission: &Admission) -> Option<Self> {
        let space = admission.space()?;
        Some(Self {
            user_id: admission.user_id,
            space: SpaceRef {
                id: space.id.get(),
                name: space.name.clone(),
            },
            author: Author::Connection {
                connection_id: admission.connection_id,
                agent_id: admission.agent().map(|agent| agent.id),
            },
            audit_entry: admission.entry.map(|entry| entry.0),
        })
    }

    pub async fn owned(user: &User, id: TaskId) -> laravel::Result<Option<Self>> {
        let row: Option<OwnedRow> = Within::owner(user)
            .tasks()
            .filter(col("tasks.id").eq(id.0))
            .select(["spaces.id", "spaces.name"])
            .first()
            .await?;
        Ok(row.map(|row| Self {
            user_id: user.id,
            space: SpaceRef {
                id: row.id,
                name: row.name,
            },
            author: Author::User,
            audit_entry: None,
        }))
    }

    fn task(&self, id: TaskId) -> Builder {
        db::table("tasks")
            .filter(col("user_id").eq(self.user_id) & col("space_id").eq(self.space.id) & col("id").eq(id.0))
    }

    async fn append(&self, task_id: i64, entry: NewEntry<'_>, now: Timestamp) -> laravel::Result<()> {
        db::table("task_entries")
            .insert(values! {
                user_id: self.user_id,
                task_id: task_id,
                kind: entry.kind.as_str(),
                body: entry.body,
                from_status: entry.from.map(Status::as_str),
                to_status: entry.to.map(Status::as_str),
                author_agent_id: self.author.agent_id(),
                author_connection_id: self.author.connection_id(),
                created_at: now,
            })
            .await?;
        Ok(())
    }

    async fn latest_question(&self, task_id: i64) -> laravel::Result<Option<AskedRow>> {
        db::table("task_entries")
            .filter(col("user_id").eq(self.user_id) & col("task_id").eq(task_id))
            .filter(col("kind").eq(EntryKind::Status.as_str()))
            .filter(col("to_status").eq(Status::WaitingOnYou.as_str()))
            .select(["id", "body"])
            .order_by(col("id").desc())
            .first()
            .await
    }

    async fn alert(&self, question: &Paragraphs) -> laravel::Result<()> {
        let Some(audit_entry) = self.audit_entry else {
            return Ok(());
        };
        let message: String = question
            .as_str()
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(crate::notifications::MESSAGE_MAX_CHARS)
            .collect();
        create!(Notification {
            user_id: self.user_id,
            audit_entry_id: audit_entry,
            message: message,
            details: Some(question.as_str().to_owned()),
        })
        .await?;
        Ok(())
    }

    async fn add_links(&self, task_id: i64, links: &[Link], now: Timestamp) -> laravel::Result<Vec<String>> {
        let mut added = Vec::new();
        for link in links {
            let inserted = db::table("task_links")
                .insert_or_ignore(values! {
                    user_id: self.user_id,
                    task_id: task_id,
                    kind: link.kind.as_str(),
                    url: link.url.as_str(),
                    title: link.title.as_str(),
                    created_at: now,
                })
                .await?;
            if inserted == 1 {
                added.push(link.title.as_str().to_owned());
            }
        }
        Ok(added)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Created,
    Comment,
    Status,
    Moved,
    Edited,
    Linked,
}

impl EntryKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Comment => "comment",
            Self::Status => "status",
            Self::Moved => "moved",
            Self::Edited => "edited",
            Self::Linked => "linked",
        }
    }

    fn of(stored: &str) -> Option<Self> {
        [
            Self::Created,
            Self::Comment,
            Self::Status,
            Self::Moved,
            Self::Edited,
            Self::Linked,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == stored)
    }
}

struct NewEntry<'a> {
    kind: EntryKind,
    body: Option<&'a str>,
    from: Option<Status>,
    to: Option<Status>,
}

impl<'a> NewEntry<'a> {
    const fn plain(kind: EntryKind, body: Option<&'a str>) -> Self {
        Self {
            kind,
            body,
            from: None,
            to: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Task {
    pub id: TaskId,
    pub parent: Option<TaskId>,
    pub space: SpaceRef,
    pub title: String,
    pub outcome: String,
    pub owner: Owner,
    pub status: Status,
    pub cycle_starts_on: Date,
    pub due_on: Option<Date>,
    pub closed_at: Option<Timestamp>,
    pub version: i64,
    pub created_by: Author,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Clone, Debug, Serialize)]
pub struct StoredLink {
    pub kind: LinkKind,
    pub url: String,
    pub title: String,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: i64,
    pub kind: EntryKind,
    pub body: Option<String>,
    pub from: Option<Status>,
    pub to: Option<Status>,
    pub author: Author,
    pub created_at: Timestamp,
}

#[derive(Clone, Debug)]
pub struct Detail {
    pub task: Task,
    pub parent: Option<ParentRef>,
    pub subtasks: Vec<Task>,
    pub links: Vec<StoredLink>,
    pub entries: Vec<Entry>,
}

#[derive(db::FromRow)]
struct TaskRow {
    id: i64,
    parent_id: Option<i64>,
    space_id: i64,
    space_name: String,
    title: String,
    outcome: String,
    owner_agent_id: Option<i64>,
    status: String,
    cycle_starts_on: Date,
    due_on: Option<Date>,
    closed_at: Option<Timestamp>,
    version: i64,
    created_by_connection_id: Option<i64>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl TaskRow {
    fn task(self) -> laravel::Result<Task> {
        let status = Status::of(&self.status)
            .ok_or_else(|| laravel::Error::msg(format!("A task has an unknown status: {}", self.status)))?;
        Ok(Task {
            id: TaskId(self.id),
            parent: self.parent_id.map(TaskId),
            space: SpaceRef {
                id: self.space_id,
                name: self.space_name,
            },
            title: self.title,
            outcome: self.outcome,
            owner: Owner::of(self.owner_agent_id),
            status,
            cycle_starts_on: self.cycle_starts_on,
            due_on: self.due_on,
            closed_at: self.closed_at,
            version: self.version,
            created_by: Author::of(self.created_by_connection_id, None),
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

#[derive(db::FromRow)]
struct LinkRow {
    kind: String,
    url: String,
    title: String,
}

#[derive(db::FromRow)]
struct EntryRow {
    id: i64,
    kind: String,
    body: Option<String>,
    from_status: Option<String>,
    to_status: Option<String>,
    author_agent_id: Option<i64>,
    author_connection_id: Option<i64>,
    created_at: Timestamp,
}

impl EntryRow {
    fn entry(self) -> Option<Entry> {
        EntryKind::of(&self.kind).map(|kind| Entry {
            id: self.id,
            kind,
            body: self.body,
            from: self.from_status.as_deref().and_then(Status::of),
            to: self.to_status.as_deref().and_then(Status::of),
            author: Author::of(self.author_connection_id, self.author_agent_id),
            created_at: self.created_at,
        })
    }
}

#[derive(Clone, Debug, Serialize, db::FromRow)]
pub struct ParentRef {
    pub id: i64,
    pub title: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub done: u64,
    pub open: u64,
    pub total: u64,
}

impl Progress {
    fn count(&mut self, status: Status) {
        self.total += 1;
        self.done += u64::from(status == Status::Done);
        self.open += u64::from(!status.is_closed());
    }

    pub fn of_subtasks(parent: TaskId, subtasks: &[Task]) -> HashMap<TaskId, Self> {
        if subtasks.is_empty() {
            return HashMap::new();
        }
        let mut progress = Self::default();
        for task in subtasks {
            progress.count(task.status);
        }
        HashMap::from([(parent, progress)])
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, db::FromRow)]
pub struct Blocking {
    pub id: i64,
    pub title: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rows {
    All,
    Roots,
}

#[derive(db::FromRow)]
struct LockedParent {
    status: String,
    cycle_starts_on: Date,
    parent_id: Option<i64>,
}

#[derive(db::FromRow)]
struct Locked {
    parent_id: Option<i64>,
    title: String,
    outcome: String,
    owner_agent_id: Option<i64>,
    status: String,
    cycle_starts_on: Date,
    due_on: Option<Date>,
    version: i64,
}

#[derive(db::FromRow)]
struct AskedRow {
    id: i64,
    body: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    closed_at: Timestamp,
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
        let closed_at = Timestamp::from_microsecond(micros.parse().ok()?).ok()?;
        Some(Self { closed_at, id })
    }
}

impl fmt::Display for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.closed_at.as_microsecond(), self.id)
    }
}

impl Serialize for Cursor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[derive(Clone, Debug)]
pub struct Closed {
    pub tasks: Vec<Task>,
    pub next: Option<Cursor>,
}

#[derive(Clone, Debug)]
pub struct Draft {
    pub parent: Option<TaskId>,
    pub title: Line,
    pub outcome: Line,
    pub owner: OwnerClaim,
    pub cycle: Which,
    pub due_on: Option<Date>,
    pub links: Vec<Link>,
}

#[derive(Clone, Debug, Default)]
pub struct Patch {
    pub status: Option<Status>,
    pub title: Option<Line>,
    pub outcome: Option<Line>,
    pub owner: Option<OwnerClaim>,
    pub due_on: Option<Option<Date>>,
    pub add_links: Vec<Link>,
    pub move_reason: Option<Paragraphs>,
    pub question: Option<Paragraphs>,
}

impl Patch {
    pub fn is_empty(&self) -> bool {
        self.status.is_none()
            && self.title.is_none()
            && self.outcome.is_none()
            && self.owner.is_none()
            && self.due_on.is_none()
            && self.add_links.is_empty()
            && self.move_reason.is_none()
            && self.question.is_none()
    }

    pub fn status(status: Status) -> Self {
        Self {
            status: Some(status),
            ..Self::default()
        }
    }

    pub fn moving(reason: Paragraphs) -> Self {
        Self {
            move_reason: Some(reason),
            ..Self::default()
        }
    }

    fn handles_leftover(&self) -> bool {
        let only_drop = self.status == Some(Status::Dropped) && self.move_reason.is_none();
        let only_move = self.move_reason.is_some() && self.status.is_none();
        let nothing_else = self.title.is_none()
            && self.outcome.is_none()
            && self.owner.is_none()
            && self.due_on.is_none()
            && self.question.is_none();
        nothing_else && self.add_links.is_empty() && (only_drop || only_move)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Receipt {
    pub id: TaskId,
    pub title: String,
    pub space: SpaceRef,
    pub status: Status,
    pub version: i64,
    #[serde(skip)]
    pub asked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Written<T> {
    Done(T),
    NotFound,
    VersionConflict,
    Closed,
    Leftover,
    NotLeftover,
    NotWaiting,
    QuestionChanged,
    UnknownOwner(Vec<String>),
    ParentNotFound,
    ParentClosed,
    ParentIsSubtask,
    ParentLeftover,
    OpenSubtasks(Vec<Blocking>),
    MoveParent,
}

#[derive(Clone, Debug)]
pub struct NamedConnection {
    pub name: String,
    pub liveness: Liveness,
}

pub async fn open(within: &Within) -> laravel::Result<Vec<Task>> {
    within
        .tasks()
        .filter(col("tasks.closed_at").is_null())
        .select(TASK_COLUMNS)
        .order_by(col("tasks.created_at").asc())
        .order_by(col("tasks.id").asc())
        .get::<TaskRow>()
        .await?
        .into_iter()
        .map(TaskRow::task)
        .collect()
}

pub async fn open_through(within: &Within, last_day: Date) -> laravel::Result<u64> {
    within
        .tasks()
        .filter(col("tasks.closed_at").is_null())
        .filter(col("tasks.parent_id").is_null())
        .filter(col("tasks.cycle_starts_on").le(last_day))
        .count()
        .await
}

#[derive(db::FromRow)]
struct ChildRow {
    parent_id: i64,
    status: String,
}

pub async fn progress(within: &Within, parents: &[TaskId]) -> laravel::Result<HashMap<TaskId, Progress>> {
    if parents.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<ChildRow> = within
        .tasks()
        .filter(col("tasks.parent_id").is_in(parents.iter().map(|id| id.0).collect::<Vec<_>>()))
        .select(["tasks.parent_id", "tasks.status"])
        .get()
        .await?;
    let mut counted: HashMap<TaskId, Progress> = HashMap::new();
    for row in rows {
        if let Some(status) = Status::of(&row.status) {
            counted.entry(TaskId(row.parent_id)).or_default().count(status);
        }
    }
    Ok(counted)
}

pub async fn waiting_from(within: &Within, first_day: Date) -> laravel::Result<u64> {
    within
        .tasks()
        .filter(col("tasks.closed_at").is_null())
        .filter(col("tasks.status").eq(Status::WaitingOnYou.as_str()))
        .filter(col("tasks.cycle_starts_on").ge(first_day))
        .count()
        .await
}

#[derive(db::FromRow)]
struct WaitingRow {
    id: i64,
    parent_id: Option<i64>,
}

pub async fn roots_waiting_from(within: &Within, first_day: Date) -> laravel::Result<u64> {
    let rows: Vec<WaitingRow> = within
        .tasks()
        .filter(col("tasks.closed_at").is_null())
        .filter(col("tasks.status").eq(Status::WaitingOnYou.as_str()))
        .filter(col("tasks.cycle_starts_on").ge(first_day))
        .select(["tasks.id", "tasks.parent_id"])
        .get()
        .await?;
    let roots: HashSet<i64> = rows.iter().map(|row| row.parent_id.unwrap_or(row.id)).collect();
    Ok(u64::try_from(roots.len()).unwrap_or(u64::MAX))
}
#[derive(db::FromRow)]
struct QuestionRow {
    task_id: i64,
    id: i64,
    kind: String,
    body: Option<String>,
    from_status: Option<String>,
    to_status: Option<String>,
    author_agent_id: Option<i64>,
    author_connection_id: Option<i64>,
    created_at: Timestamp,
}

pub async fn questions(within: &Within, tasks: &[TaskId]) -> laravel::Result<HashMap<TaskId, Entry>> {
    if tasks.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = db::table("task_entries")
        .use_write_connection()
        .filter(col("user_id").eq(within.user_id))
        .filter(col("task_id").is_in(tasks.iter().map(|id| id.0).collect::<Vec<_>>()))
        .filter(col("kind").eq(EntryKind::Status.as_str()))
        .filter(col("to_status").eq(Status::WaitingOnYou.as_str()))
        .select([
            "task_id",
            "id",
            "kind",
            "body",
            "from_status",
            "to_status",
            "author_agent_id",
            "author_connection_id",
            "created_at",
        ])
        .order_by(col("id").asc())
        .get::<QuestionRow>()
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let task = TaskId(row.task_id);
            EntryRow {
                id: row.id,
                kind: row.kind,
                body: row.body,
                from_status: row.from_status,
                to_status: row.to_status,
                author_agent_id: row.author_agent_id,
                author_connection_id: row.author_connection_id,
                created_at: row.created_at,
            }
            .entry()
            .map(|entry| (task, entry))
        })
        .collect())
}

pub async fn closed_since_count(within: &Within, since: Timestamp) -> laravel::Result<u64> {
    within
        .tasks()
        .filter(col("tasks.closed_at").ge(since))
        .filter(col("tasks.parent_id").is_null())
        .count()
        .await
}

pub async fn closed_count(within: &Within) -> laravel::Result<u64> {
    within
        .tasks()
        .filter(col("tasks.closed_at").is_not_null())
        .filter(col("tasks.parent_id").is_null())
        .count()
        .await
}

#[derive(db::FromRow)]
struct NameRow {
    id: i64,
    name: String,
}

impl NameRow {
    fn matching(rows: &[Self], term: &str) -> Vec<i64> {
        rows.iter()
            .filter(|row| search_text::search_key(&row.name, "").contains(term))
            .map(|row| row.id)
            .collect()
    }
}

pub async fn closed(
    within: &Within,
    rows: Rows,
    terms: &Terms,
    after: Option<Cursor>,
    limit: u64,
) -> laravel::Result<Closed> {
    let mut query = within
        .tasks()
        .filter(col("tasks.closed_at").is_not_null())
        .when(rows == Rows::Roots, |query| {
            query.filter(col("tasks.parent_id").is_null())
        });
    if !terms.is_empty() {
        let (agents, spaces) = tokio::try_join!(
            db::table("agents")
                .use_write_connection()
                .filter(col("user_id").eq(within.user_id))
                .select(["id", "name"])
                .get::<NameRow>(),
            db::table("spaces")
                .use_write_connection()
                .filter(col("user_id").eq(within.user_id))
                .select(["id", "name"])
                .get::<NameRow>()
        )?;
        for (pattern, term) in terms.patterns().into_iter().zip(terms.folded()) {
            let text = db::raw!("tasks.search_key LIKE {pattern} ESCAPE '!'");
            let owners = NameRow::matching(&agents, term);
            let rooms = NameRow::matching(&spaces, term);
            query = match (owners.is_empty(), rooms.is_empty()) {
                (true, true) => query.filter(text),
                (false, true) => query.filter(text | col("tasks.owner_agent_id").is_in(owners)),
                (true, false) => query.filter(text | col("tasks.space_id").is_in(rooms)),
                (false, false) => {
                    query.filter(text | col("tasks.owner_agent_id").is_in(owners) | col("tasks.space_id").is_in(rooms))
                }
            };
        }
    }
    if let Some(after) = after {
        query = query.filter(
            col("tasks.closed_at").lt(after.closed_at)
                | (col("tasks.closed_at").eq(after.closed_at) & col("tasks.id").lt(after.id)),
        );
    }
    let rows: Vec<TaskRow> = query
        .select(TASK_COLUMNS)
        .order_by(col("tasks.closed_at").desc())
        .order_by(col("tasks.id").desc())
        .limit(limit + 1)
        .get()
        .await?;
    let mut tasks = rows
        .into_iter()
        .map(TaskRow::task)
        .collect::<laravel::Result<Vec<_>>>()?;
    let next = if tasks.len() as u64 > limit {
        tasks.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        tasks.last().and_then(|task| {
            task.closed_at.map(|closed_at| Cursor {
                closed_at,
                id: task.id.0,
            })
        })
    } else {
        None
    };
    Ok(Closed { tasks, next })
}

pub async fn get(within: &Within, id: TaskId) -> laravel::Result<Option<Detail>> {
    let read = db::transaction(async |_| {
        let row: Option<TaskRow> = within
            .tasks()
            .filter(col("tasks.id").eq(id.0))
            .select(TASK_COLUMNS)
            .shared_lock()
            .first()
            .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let links = db::table("task_links")
            .use_write_connection()
            .filter(col("user_id").eq(within.user_id) & col("task_id").eq(id.0))
            .select(["kind", "url", "title"])
            .order_by(col("id").asc())
            .get::<LinkRow>()
            .await?;
        let entries = db::table("task_entries")
            .use_write_connection()
            .filter(col("user_id").eq(within.user_id) & col("task_id").eq(id.0))
            .select([
                "id",
                "kind",
                "body",
                "from_status",
                "to_status",
                "author_agent_id",
                "author_connection_id",
                "created_at",
            ])
            .order_by(col("id").asc())
            .get::<EntryRow>()
            .await?;
        let parent: Option<ParentRef> = match row.parent_id {
            Some(parent_id) => {
                within
                    .tasks()
                    .filter(col("tasks.id").eq(parent_id))
                    .select(["tasks.id", "tasks.title"])
                    .first()
                    .await?
            }
            None => None,
        };
        let subtasks: Vec<TaskRow> = within
            .tasks()
            .filter(col("tasks.parent_id").eq(id.0))
            .select(TASK_COLUMNS)
            .order_by(col("tasks.id").asc())
            .get()
            .await?;
        Ok(Some((row, links, entries, parent, subtasks)))
    })
    .await?;
    let Some((row, links, entries, parent, subtasks)) = read else {
        return Ok(None);
    };
    let task = row.task()?;
    let subtasks = subtasks
        .into_iter()
        .map(TaskRow::task)
        .collect::<laravel::Result<Vec<_>>>()?;
    let links = links
        .into_iter()
        .filter_map(|row| {
            LinkKind::of(&row.kind).map(|kind| StoredLink {
                kind,
                url: row.url,
                title: row.title,
            })
        })
        .collect();
    let entries = entries.into_iter().filter_map(EntryRow::entry).collect();
    Ok(Some(Detail {
        task,
        parent,
        subtasks,
        links,
        entries,
    }))
}

pub async fn create(place: &Place, draft: &Draft, calendar: &Calendar) -> laravel::Result<Written<Receipt>> {
    let written = db::transaction_with_attempts(3, async |_| {
        reserve_sqlite_writer().await?;
        let cycle_starts_on = match draft.parent {
            None => calendar.pick(laravel::now().timestamp(), draft.cycle).starts_on,
            Some(parent) => {
                let locked: Option<LockedParent> = place
                    .task(parent)
                    .lock_for_update()
                    .select(["status", "cycle_starts_on", "parent_id"])
                    .first()
                    .await?;
                let Some(locked) = locked else {
                    return Ok(Written::ParentNotFound);
                };
                if locked.parent_id.is_some() {
                    return Ok(Written::ParentIsSubtask);
                }
                if Status::of(&locked.status).is_none_or(Status::is_closed) {
                    return Ok(Written::ParentClosed);
                }
                if locked.cycle_starts_on < calendar.current(laravel::now().timestamp()).starts_on {
                    return Ok(Written::ParentLeftover);
                }
                locked.cycle_starts_on
            }
        };
        let owner = match resolve_owner(place.user_id, &draft.owner).await? {
            Ok(owner) => owner,
            Err(valid_names) => return Ok(Written::UnknownOwner(valid_names)),
        };
        let now = laravel::now().timestamp();
        if let Some(parent) = draft.parent {
            place
                .task(parent)
                .update(values! { version: col("version") + 1, updated_at: now })
                .await?;
        }
        let search_key = search_text::search_key(draft.title.as_str(), draft.outcome.as_str());
        let id = db::table("tasks")
            .insert_get_id(
                values! {
                    user_id: place.user_id,
                    space_id: place.space.id,
                    parent_id: draft.parent.map(|parent| parent.0),
                    title: draft.title.as_str(),
                    outcome: draft.outcome.as_str(),
                    search_key: search_key.as_str(),
                    owner_agent_id: owner.agent_id(),
                    status: Status::ToDo.as_str(),
                    cycle_starts_on: cycle_starts_on,
                    due_on: draft.due_on,
                    version: 1_i64,
                    created_by_connection_id: place.author.connection_id(),
                    created_at: now,
                    updated_at: now,
                },
                "id",
            )
            .await?;
        place.append(id, NewEntry::plain(EntryKind::Created, None), now).await?;
        place.add_links(id, &draft.links, now).await?;
        Ok(Written::Done(Receipt {
            id: TaskId(id),
            title: draft.title.as_str().to_owned(),
            space: place.space.clone(),
            status: Status::ToDo,
            version: 1,
            asked: false,
        }))
    })
    .await?;
    if matches!(written, Written::Done(_)) {
        events::publish(TasksUpdated { user_id: place.user_id }).await;
    }
    Ok(written)
}

pub async fn update(
    place: &Place,
    id: TaskId,
    expected_version: i64,
    patch: &Patch,
    current: Cycle,
) -> laravel::Result<Written<Receipt>> {
    let written = db::transaction_with_attempts(3, async |_| {
        reserve_sqlite_writer().await?;
        let locked: Option<Locked> = place
            .task(id)
            .lock_for_update()
            .select([
                "parent_id",
                "title",
                "outcome",
                "owner_agent_id",
                "status",
                "cycle_starts_on",
                "due_on",
                "version",
            ])
            .first()
            .await?;
        let Some(locked) = locked else {
            return Ok(Written::NotFound);
        };
        if locked.version != expected_version {
            return Ok(Written::VersionConflict);
        }
        let status = Status::of(&locked.status)
            .ok_or_else(|| laravel::Error::msg(format!("A task has an unknown status: {}", locked.status)))?;
        if status.is_closed() {
            return Ok(Written::Closed);
        }
        let leftover = locked.cycle_starts_on < current.starts_on;
        if leftover && !patch.handles_leftover() {
            return Ok(Written::Leftover);
        }
        if !leftover && patch.move_reason.is_some() {
            return Ok(Written::NotLeftover);
        }
        if locked.parent_id.is_some() && patch.move_reason.is_some() {
            return Ok(Written::MoveParent);
        }
        let closing = patch.status.is_some_and(Status::is_closed);
        let open_subtasks: Vec<Blocking> = if locked.parent_id.is_none() && (closing || patch.move_reason.is_some()) {
            db::table("tasks")
                .lock_for_update()
                .filter(col("user_id").eq(place.user_id) & col("parent_id").eq(id.0))
                .filter(col("closed_at").is_null())
                .select(["id", "title"])
                .order_by(col("id").asc())
                .get()
                .await?
        } else {
            Vec::new()
        };
        if closing && !open_subtasks.is_empty() {
            return Ok(Written::OpenSubtasks(open_subtasks));
        }
        let owner = match &patch.owner {
            None => Owner::of(locked.owner_agent_id),
            Some(claim) => match resolve_owner(place.user_id, claim).await? {
                Ok(owner) => owner,
                Err(valid_names) => return Ok(Written::UnknownOwner(valid_names)),
            },
        };

        let now = laravel::now().timestamp();
        let title = patch.title.as_ref().map_or(locked.title.as_str(), Line::as_str);
        let outcome = patch.outcome.as_ref().map_or(locked.outcome.as_str(), Line::as_str);
        let due_on = patch.due_on.unwrap_or(locked.due_on);
        let next_status = patch.status.unwrap_or(status);
        let cycle_starts_on = if patch.move_reason.is_some() {
            current.starts_on
        } else {
            locked.cycle_starts_on
        };

        let mut edited = Vec::new();
        if title != locked.title {
            edited.push("title");
        }
        if outcome != locked.outcome {
            edited.push("outcome");
        }
        if owner.agent_id() != locked.owner_agent_id {
            edited.push("owner");
        }
        if due_on != locked.due_on {
            edited.push("due date");
        }
        let added = place.add_links(id.0, &patch.add_links, now).await?;
        let moved = cycle_starts_on != locked.cycle_starts_on;
        let asked = match &patch.question {
            Some(question) if status == Status::WaitingOnYou => {
                let latest = place.latest_question(id.0).await?;
                latest.and_then(|row| row.body).as_deref() != Some(question.as_str())
            }
            Some(_) => true,
            None => false,
        };
        let restatused = next_status != status || asked;
        if edited.is_empty() && added.is_empty() && !moved && !restatused {
            return Ok(Written::Done(Receipt {
                id,
                title: locked.title.clone(),
                space: place.space.clone(),
                status,
                version: locked.version,
                asked: false,
            }));
        }

        let updated = place
            .task(id)
            .filter(col("version").eq(expected_version))
            .update(values! {
                title: title,
                outcome: outcome,
                search_key: search_text::search_key(title, outcome),
                owner_agent_id: owner.agent_id(),
                status: next_status.as_str(),
                cycle_starts_on: cycle_starts_on,
                due_on: due_on,
                closed_at: next_status.is_closed().then_some(now),
                version: col("version") + 1,
                updated_at: now,
            })
            .await?;
        if updated != 1 {
            return Ok(Written::VersionConflict);
        }
        if moved {
            let reason = patch.move_reason.as_ref().map(Paragraphs::as_str);
            place
                .append(id.0, NewEntry::plain(EntryKind::Moved, reason), now)
                .await?;
            for subtask in &open_subtasks {
                place
                    .task(TaskId(subtask.id))
                    .update(values! {
                        cycle_starts_on: cycle_starts_on,
                        version: col("version") + 1,
                        updated_at: now,
                    })
                    .await?;
                place
                    .append(subtask.id, NewEntry::plain(EntryKind::Moved, reason), now)
                    .await?;
            }
        }
        if !edited.is_empty() {
            let fields = edited.join(", ");
            place
                .append(id.0, NewEntry::plain(EntryKind::Edited, Some(&fields)), now)
                .await?;
        }
        if !added.is_empty() {
            let titles = added.join("\n");
            place
                .append(id.0, NewEntry::plain(EntryKind::Linked, Some(&titles)), now)
                .await?;
        }
        if restatused {
            let entry = NewEntry {
                kind: EntryKind::Status,
                body: patch.question.as_ref().map(Paragraphs::as_str),
                from: Some(status),
                to: Some(next_status),
            };
            place.append(id.0, entry, now).await?;
        }
        if let (true, Some(question)) = (asked, &patch.question) {
            place.alert(question).await?;
        }
        Ok(Written::Done(Receipt {
            id,
            title: title.to_owned(),
            space: place.space.clone(),
            status: next_status,
            version: locked.version + 1,
            asked,
        }))
    })
    .await?;
    if matches!(written, Written::Done(_)) {
        events::publish(TasksUpdated { user_id: place.user_id }).await;
    }
    Ok(written)
}

pub async fn comment(place: &Place, id: TaskId, body: &Paragraphs) -> laravel::Result<Written<Receipt>> {
    let written = db::transaction_with_attempts(3, async |_| {
        reserve_sqlite_writer().await?;
        let locked: Option<Locked> = place
            .task(id)
            .lock_for_update()
            .select([
                "parent_id",
                "title",
                "outcome",
                "owner_agent_id",
                "status",
                "cycle_starts_on",
                "due_on",
                "version",
            ])
            .first()
            .await?;
        let Some(locked) = locked else {
            return Ok(Written::NotFound);
        };
        let status = Status::of(&locked.status)
            .ok_or_else(|| laravel::Error::msg(format!("A task has an unknown status: {}", locked.status)))?;
        let now = laravel::now().timestamp();
        place
            .append(id.0, NewEntry::plain(EntryKind::Comment, Some(body.as_str())), now)
            .await?;
        Ok(Written::Done(Receipt {
            id,
            title: locked.title,
            space: place.space.clone(),
            status,
            version: locked.version,
            asked: false,
        }))
    })
    .await?;
    if matches!(written, Written::Done(_)) {
        events::publish(TasksUpdated { user_id: place.user_id }).await;
    }
    Ok(written)
}

pub async fn answer(
    place: &Place,
    id: TaskId,
    question: i64,
    body: &Paragraphs,
    current: Cycle,
) -> laravel::Result<Written<Receipt>> {
    let written = db::transaction_with_attempts(3, async |_| {
        reserve_sqlite_writer().await?;
        let locked: Option<Locked> = place
            .task(id)
            .lock_for_update()
            .select([
                "parent_id",
                "title",
                "outcome",
                "owner_agent_id",
                "status",
                "cycle_starts_on",
                "due_on",
                "version",
            ])
            .first()
            .await?;
        let Some(locked) = locked else {
            return Ok(Written::NotFound);
        };
        if Status::of(&locked.status) != Some(Status::WaitingOnYou) {
            return Ok(Written::NotWaiting);
        }
        if locked.cycle_starts_on < current.starts_on {
            return Ok(Written::Leftover);
        }
        let latest = place.latest_question(id.0).await?;
        if latest.map(|row| row.id) != Some(question) {
            return Ok(Written::QuestionChanged);
        }
        let now = laravel::now().timestamp();
        place
            .task(id)
            .update(values! {
                status: Status::InProgress.as_str(),
                version: col("version") + 1,
                updated_at: now,
            })
            .await?;
        place
            .append(id.0, NewEntry::plain(EntryKind::Comment, Some(body.as_str())), now)
            .await?;
        let entry = NewEntry {
            kind: EntryKind::Status,
            body: None,
            from: Some(Status::WaitingOnYou),
            to: Some(Status::InProgress),
        };
        place.append(id.0, entry, now).await?;
        Ok(Written::Done(Receipt {
            id,
            title: locked.title,
            space: place.space.clone(),
            status: Status::InProgress,
            version: locked.version + 1,
            asked: false,
        }))
    })
    .await?;
    if matches!(written, Written::Done(_)) {
        events::publish(TasksUpdated { user_id: place.user_id }).await;
    }
    Ok(written)
}

pub async fn owner_names(
    user_id: i64,
    tasks: &[&Task],
    entries: &[Entry],
) -> laravel::Result<HashMap<i64, agents::Named>> {
    let mut ids: Vec<i64> = tasks
        .iter()
        .filter_map(|task| task.owner.agent_id())
        .chain(entries.iter().filter_map(|entry| entry.author.agent_id()))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    agents::named_by_id(user_id, ids).await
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

async fn resolve_owner(user_id: i64, claim: &OwnerClaim) -> laravel::Result<Result<Owner, Vec<String>>> {
    match claim {
        OwnerClaim::User => Ok(Ok(Owner::User)),
        OwnerClaim::Agent(name) => match agents::resolve_locked(user_id, name.as_str()).await? {
            Some(AgentRef { id, .. }) => Ok(Ok(Owner::Agent(id))),
            None => Ok(Err(agents::live_names(user_id).await?)),
        },
    }
}
