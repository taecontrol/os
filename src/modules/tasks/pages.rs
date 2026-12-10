use std::collections::HashMap;

use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::Serialize;

use super::KEY;
use super::cycles::{Calendar, Cycle, Placement};
use super::store::{
    self, Author, Cursor, Entry, EntryKind, NamedConnection, Owner, ParentRef, Progress, SpaceRef, StoredLink, Task,
    TaskId, Within,
};
use super::text::Status;
use crate::agents::Named;
use crate::events::Changes;
use crate::models::{Liveness, User};
use crate::modules::notes::text::Terms;
use crate::modules::{self, ModuleKey, Switch};

const HISTORY_PAGE_SIZE: u64 = 30;

pub fn routes(route: &mut Router) {
    route.get("/tasks", index);
    route.get("/tasks/{task}", show);
}

#[laravel::query]
pub struct TasksQuery {
    view: Option<String>,
    query: Option<String>,
    cursor: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum View {
    This,
    Next,
    History,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum ShownOwner {
    You,
    Agent { id: i64, name: String, deleted: bool },
}

impl ShownOwner {
    fn of(owner: Owner, names: &HashMap<i64, Named>) -> Self {
        match owner {
            Owner::User => Self::You,
            Owner::Agent(id) => {
                let named = names.get(&id);
                Self::Agent {
                    id,
                    name: named.map_or_else(|| "Agent".to_owned(), |named| named.name.clone()),
                    deleted: named.is_none_or(|named| named.deleted),
                }
            }
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    id: TaskId,
    title: String,
    outcome: String,
    space: SpaceRef,
    owner: ShownOwner,
    status: Status,
    placement: Placement,
    due_on: Option<Date>,
    closed_at: Option<Timestamp>,
    closed_on: Option<Date>,
    closed_in: Option<ClosedIn>,
    version: i64,
    question: Option<Asked>,
    parent: Option<ParentRef>,
    progress: Option<Progress>,
    #[serde(skip)]
    parent_id: Option<TaskId>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Asked {
    id: i64,
    body: String,
    by: Byline,
    asked_at: Timestamp,
}

impl Asked {
    fn of(entry: &Entry, agents: &HashMap<i64, Named>, connections: &HashMap<i64, NamedConnection>) -> Self {
        Self {
            id: entry.id,
            body: entry.body.clone().unwrap_or_default(),
            by: byline(entry.author, agents, connections),
            asked_at: entry.created_at,
        }
    }
}

impl Listed {
    fn within(mut self, parents: &HashMap<TaskId, String>, progress: &HashMap<TaskId, Progress>) -> Self {
        self.progress = progress.get(&self.id).copied();
        self.parent = self.parent_id.and_then(|id| {
            parents.get(&id).map(|title| ParentRef {
                id: id.get(),
                title: title.clone(),
            })
        });
        self
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ClosedIn {
    starts_on: Date,
    ends_on: Date,
}

impl Listed {
    fn of(task: Task, calendar: &Calendar, current: Cycle, names: &HashMap<i64, Named>, asked: Option<Asked>) -> Self {
        let closed_on = task.closed_at.map(|at| calendar.today(at));
        Self {
            parent: None,
            progress: None,
            parent_id: task.parent,
            question: asked.filter(|_| task.status == Status::WaitingOnYou),
            version: task.version,
            closed_on,
            closed_in: closed_on.map(|day| {
                let cycle = calendar.containing(day);
                ClosedIn {
                    starts_on: cycle.starts_on,
                    ends_on: cycle.ends_on,
                }
            }),
            placement: Placement::of(task.status.is_closed(), task.cycle_starts_on, current),
            owner: ShownOwner::of(task.owner, names),
            id: task.id,
            title: task.title,
            outcome: task.outcome,
            space: task.space,
            status: task.status,
            due_on: task.due_on,
            closed_at: task.closed_at,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CycleView {
    starts_on: Date,
    ends_on: Date,
    today: Date,
    day: i64,
    days: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Byline {
    You,
    Agent {
        agent: Option<String>,
        #[serde(rename = "agentDeleted")]
        agent_deleted: bool,
        connection: Option<String>,
        status: Option<Liveness>,
    },
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ShownEntry {
    id: i64,
    kind: store::EntryKind,
    by: Byline,
    body: Option<String>,
    from_status: Option<Status>,
    to_status: Option<Status>,
    created_at: Timestamp,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    #[serde(flatten)]
    task: Listed,
    cycle_starts_on: Date,
    created_at: Timestamp,
    links: Vec<StoredLink>,
    timeline: Vec<ShownEntry>,
    subtasks: Vec<Listed>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeSummary {
    open: u64,
    waiting: u64,
    paused: bool,
}

pub async fn index(Authenticated(user): Authenticated<User>, Query(query): Query<TasksQuery>) -> laravel::Result<Page> {
    let view = match query.view.as_deref() {
        Some("next") => View::Next,
        Some("history") => View::History,
        _ => View::This,
    };
    let calendar = Calendar::configured();
    let now = laravel::now().timestamp();
    let current = calendar.current(now);
    let today = calendar.today(now);
    let cycle = CycleView {
        starts_on: current.starts_on,
        ends_on: current.ends_on,
        today,
        day: (today - current.starts_on).get_days().into(),
        days: (current.ends_on - current.starts_on).get_days().into(),
    };
    let changes = Changes::of(user.id);
    let paused = is_paused().await?;
    let owner = Within::owner(&user);
    let raw_query = query.query.unwrap_or_default();

    let page = inertia::render(
        "Tasks/Index",
        props! {
            account => user.id,
            view => view,
            cycle => cycle,
            paused => paused,
            query => raw_query.clone(),
            closedThisCycle => inertia::live(
                closed_since(&owner, calendar.starts_at(current)).await?,
                changes.tasks()?,
            ),
            historyCount => inertia::live(store::closed_count(&owner).await?, changes.tasks()?),
            checkedAt => inertia::live(now, changes.tasks()?).live(changes.agents()?),
        },
    )
    .with_header("cache-control", "private, no-store");

    if view == View::History {
        let terms = Terms::within_limits(&raw_query);
        let after = query.cursor.as_deref().and_then(Cursor::parse);
        let closed = store::closed(&owner, store::Rows::Roots, &terms, after, HISTORY_PAGE_SIZE).await?;
        let ids: Vec<TaskId> = closed.tasks.iter().map(|task| task.id).collect();
        let listed: Vec<&Task> = closed.tasks.iter().collect();
        let (names, progress) =
            tokio::try_join!(store::owner_names(user.id, &listed, &[]), store::progress(&owner, &ids))?;
        let tasks: Vec<Listed> = closed
            .tasks
            .into_iter()
            .map(|task| Listed::of(task, &calendar, current, &names, None).within(&HashMap::new(), &progress))
            .collect();
        let page = page.with(
            "nextCursor",
            inertia::live(closed.next, changes.tasks()?)
                .live(changes.agents()?)
                .live(changes.spaces()?),
        );
        return Ok(if after.is_none() {
            page.with(
                "tasks",
                inertia::live(tasks, changes.tasks()?)
                    .live(changes.agents()?)
                    .live(changes.spaces()?),
            )
        } else {
            page.with("tasks", inertia::merge(tasks))
        });
    }

    let open = store::open(&owner).await?;
    let waiting: Vec<TaskId> = open
        .iter()
        .filter(|task| task.status == Status::WaitingOnYou)
        .map(|task| task.id)
        .collect();
    let mut questions = store::questions(&owner, &waiting).await?;
    let asked: Vec<Entry> = questions.values().cloned().collect();
    let authors: Vec<Author> = asked.iter().map(|entry| entry.author).collect();
    let listed: Vec<&Task> = open.iter().collect();
    let ids: Vec<TaskId> = open.iter().map(|task| task.id).collect();
    let parents: HashMap<TaskId, String> = open.iter().map(|task| (task.id, task.title.clone())).collect();
    let (names, connections, progress) = tokio::try_join!(
        store::owner_names(user.id, &listed, &asked),
        store::connections_named(user.id, &authors),
        store::progress(&owner, &ids)
    )?;
    let tasks: Vec<Listed> = open
        .into_iter()
        .map(|task| {
            let question = questions
                .remove(&task.id)
                .map(|entry| Asked::of(&entry, &names, &connections));
            Listed::of(task, &calendar, current, &names, question).within(&parents, &progress)
        })
        .collect();
    Ok(page.with("nextCursor", Option::<Cursor>::None).with(
        "tasks",
        inertia::live(tasks, changes.tasks()?)
            .live(changes.agents()?)
            .live(changes.spaces()?),
    ))
}

pub async fn show(Authenticated(user): Authenticated<User>, Params(id): Params<i64>) -> laravel::Result<Page> {
    let Some(id) = TaskId::parse(id) else {
        laravel::abort!(404);
    };
    let owner = Within::owner(&user);
    let (detail, paused) = tokio::try_join!(store::get(&owner, id), is_paused())?;
    let Some(detail) = detail else {
        laravel::abort!(404);
    };
    let calendar = Calendar::configured();
    let now = laravel::now().timestamp();
    let current = calendar.current(now);
    let authors: Vec<Author> = detail.entries.iter().map(|entry| entry.author).collect();
    let owned: Vec<&Task> = std::iter::once(&detail.task).chain(&detail.subtasks).collect();
    let (agents, connections) = tokio::try_join!(
        store::owner_names(user.id, &owned, &detail.entries),
        store::connections_named(user.id, &authors)
    )?;
    let question = detail
        .entries
        .iter()
        .rev()
        .find(|entry| entry.kind == EntryKind::Status && entry.to == Some(Status::WaitingOnYou))
        .map(|entry| Asked::of(entry, &agents, &connections));
    let timeline = detail
        .entries
        .into_iter()
        .map(|entry| ShownEntry {
            id: entry.id,
            kind: entry.kind,
            by: byline(entry.author, &agents, &connections),
            body: entry.body,
            from_status: entry.from,
            to_status: entry.to,
            created_at: entry.created_at,
        })
        .collect();
    let progress = Progress::of_subtasks(detail.task.id, &detail.subtasks);
    let parents: HashMap<TaskId, String> = detail
        .parent
        .iter()
        .filter_map(|parent| TaskId::parse(parent.id).map(|id| (id, parent.title.clone())))
        .collect();
    let subtasks = detail
        .subtasks
        .into_iter()
        .map(|task| Listed::of(task, &calendar, current, &agents, None))
        .collect();
    let shown = Shown {
        subtasks,
        cycle_starts_on: detail.task.cycle_starts_on,
        created_at: detail.task.created_at,
        task: Listed::of(detail.task, &calendar, current, &agents, question).within(&parents, &progress),
        links: detail.links,
        timeline,
    };
    let changes = Changes::of(user.id);

    Ok(inertia::render(
        "Tasks/Show",
        props! {
            account => user.id,
            task => inertia::live(shown, changes.tasks()?).live(changes.agents()?).live(changes.spaces()?),
            today => calendar.today(now),
            paused => paused,
            checkedAt => inertia::live(now, changes.tasks()?),
        },
    )
    .with_header("cache-control", "private, no-store"))
}

pub async fn home(user: &User, on: &[ModuleKey]) -> laravel::Result<Option<HomeSummary>> {
    let Some(switch) = modules::switch_among(KEY, on).await? else {
        return Ok(None);
    };
    let owner = Within::owner(user);
    let current = Calendar::configured().current(laravel::now().timestamp());
    let next_starts_on = current
        .ends_on
        .tomorrow()
        .map_err(|error| laravel::Error::msg(error.to_string()))?;
    let (through, waiting, waiting_next) = tokio::try_join!(
        store::open_through(&owner, current.ends_on),
        store::waiting_from(&owner, current.starts_on),
        store::roots_waiting_from(&owner, next_starts_on)
    )?;
    Ok(Some(HomeSummary {
        open: through + waiting_next,
        waiting,
        paused: switch == Switch::Off,
    }))
}

fn byline(author: Author, agents: &HashMap<i64, Named>, connections: &HashMap<i64, NamedConnection>) -> Byline {
    match author {
        Author::User => Byline::You,
        Author::Connection {
            connection_id,
            agent_id,
        } => {
            let connection = connections.get(&connection_id);
            let agent = agent_id.and_then(|id| agents.get(&id));
            Byline::Agent {
                agent: agent.map(|named| named.name.clone()),
                agent_deleted: agent.is_some_and(|named| named.deleted),
                connection: connection.map(|named| named.name.clone()),
                status: connection.map(|named| named.liveness),
            }
        }
    }
}

async fn closed_since(owner: &Within, since: Timestamp) -> laravel::Result<u64> {
    store::closed_since_count(owner, since).await
}

async fn is_paused() -> laravel::Result<bool> {
    Ok(modules::installed_switch(KEY).await? != Some(Switch::On))
}
