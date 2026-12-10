use std::collections::HashMap;

use laravel::container::Container;
use laravel::db::{self, Condition, values};
use laravel::foundation::ServiceProvider;
use laravel::model::update;
use laravel::time::Timestamp;
use rmcp::model::{CallToolResult, JsonObject, Tool, ToolAnnotations};
use serde::Serialize;
use serde_json::{Value, json};

use crate::capabilities::CapabilityKey;
use crate::config::agents::{Agents, DEFAULT_MAX_PER_USER};
use crate::events::{self, AgentsUpdated};
use crate::gate::{self, Admission, Attempt, Claims, EntryId, Failure, Finished};
use crate::mcp::{self, ToolCall};
use crate::models::{Agent, Connection};
use crate::names::{NAME_MAX_CHARS, Name};

pub const LIST: CapabilityKey = CapabilityKey::new("agents.list");
pub const CREATE: CapabilityKey = CapabilityKey::new("agents.create");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRef {
    pub id: i64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub deleted: bool,
}

#[derive(Clone, Debug)]
pub enum Saved {
    Saved(Agent),
    Missing,
    Duplicate(String),
    LimitReached(u32),
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub id: i64,
    pub name: String,
    pub created_at: Timestamp,
    pub created_via: Option<String>,
}

pub async fn create(owner_id: i64, name: &Name, created_by_connection_id: Option<i64>) -> laravel::Result<Saved> {
    if let Some(existing) = named(owner_id, name).await? {
        return Ok(Saved::Duplicate(existing.name));
    }
    let limit = max_per_user();
    if Agent::query()
        .filter(live(owner_id))
        .use_write_connection()
        .count()
        .await?
        >= u64::from(limit)
    {
        return Ok(Saved::LimitReached(limit));
    }

    let now = laravel::now().timestamp();
    let inserted = db::table("agents")
        .insert_or_ignore(values! {
            user_id: owner_id,
            name: name.as_str(),
            name_key: name.key(),
            created_by_connection_id: created_by_connection_id,
            created_at: now,
            updated_at: now,
        })
        .await?;
    let Some(agent) = named(owner_id, name).await? else {
        return Err(laravel::Error::msg("A new agent vanished right after it was saved."));
    };

    if inserted == 1 {
        events::publish(AgentsUpdated { user_id: owner_id }).await;
        Ok(Saved::Saved(agent))
    } else {
        Ok(Saved::Duplicate(agent.name))
    }
}

pub fn max_per_user() -> u32 {
    laravel::config()
        .section::<Agents>()
        .max_per_user()
        .unwrap_or(DEFAULT_MAX_PER_USER)
}

pub async fn rename(owner_id: i64, id: i64, name: &Name) -> laravel::Result<Saved> {
    let Some(agent) = find(owner_id, id).await? else {
        return Ok(Saved::Missing);
    };
    if let Some(other) = named(owner_id, name).await?
        && other.id != agent.id
    {
        return Ok(Saved::Duplicate(other.name));
    }

    match update!(Agent::query().filter(live(owner_id)).filter(Agent::id.eq(agent.id)) {
        name: name.as_str(),
        name_key: name.key(),
    })
    .await
    {
        Ok(_) => {
            events::publish(AgentsUpdated { user_id: owner_id }).await;
            Ok(find(owner_id, id).await?.map_or(Saved::Missing, Saved::Saved))
        }
        Err(error) => match named(owner_id, name).await? {
            Some(other) if other.id != agent.id => Ok(Saved::Duplicate(other.name)),
            _ if db::is_unique_violation(&error) => Ok(Saved::Duplicate(name.as_str().to_owned())),
            _ => Err(error),
        },
    }
}

pub async fn delete(owner_id: i64, id: i64) -> laravel::Result<bool> {
    let deleted = update!(Agent::query().filter(live(owner_id)).filter(Agent::id.eq(id)) {
        deleted_at: Some(laravel::now().timestamp()),
    })
    .await?;
    if deleted > 0 {
        events::publish(AgentsUpdated { user_id: owner_id }).await;
    }

    Ok(deleted > 0)
}

pub async fn find(owner_id: i64, id: i64) -> laravel::Result<Option<Agent>> {
    Agent::query()
        .filter(live(owner_id))
        .use_write_connection()
        .filter(Agent::id.eq(id))
        .first()
        .await
}

pub async fn listed(owner_id: i64) -> laravel::Result<Vec<Listed>> {
    let (agents, connections) = tokio::try_join!(
        Agent::query()
            .filter(live(owner_id))
            .use_write_connection()
            .order_by(Agent::name_key.asc())
            .order_by(Agent::id.asc())
            .get(),
        Connection::query()
            .use_write_connection()
            .filter(Connection::user_id.eq(owner_id))
            .get()
    )?;
    let connection_names: HashMap<i64, String> = connections
        .into_iter()
        .map(|connection| (connection.id, connection.name))
        .collect();

    Ok(agents
        .into_iter()
        .map(|agent| Listed {
            id: agent.id,
            created_via: agent
                .created_by_connection_id
                .and_then(|id| connection_names.get(&id).cloned()),
            name: agent.name,
            created_at: agent.created_at,
        })
        .collect())
}

pub async fn count(owner_id: i64) -> laravel::Result<u64> {
    Agent::query()
        .filter(live(owner_id))
        .use_write_connection()
        .count()
        .await
}

pub async fn live_names(owner_id: i64) -> laravel::Result<Vec<String>> {
    Ok(Agent::query()
        .filter(live(owner_id))
        .use_write_connection()
        .order_by(Agent::name_key.asc())
        .order_by(Agent::id.asc())
        .get()
        .await?
        .into_iter()
        .map(|agent| agent.name)
        .collect())
}

pub async fn resolve_locked(owner_id: i64, claimed: &str) -> laravel::Result<Option<AgentRef>> {
    let Ok(name) = Name::parse(claimed) else {
        return Ok(None);
    };

    Ok(Agent::query()
        .filter(live(owner_id))
        .filter(Agent::name_key.eq(name.key()))
        .shared_lock()
        .first()
        .await?
        .map(|agent| AgentRef {
            id: agent.id,
            name: agent.name,
        }))
}

pub async fn named_by_id(owner_id: i64, ids: Vec<i64>) -> laravel::Result<HashMap<i64, Named>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }

    Ok(Agent::query()
        .use_write_connection()
        .filter(Agent::user_id.eq(owner_id) & Agent::id.is_in(ids))
        .get()
        .await?
        .into_iter()
        .map(|agent| {
            (
                agent.id,
                Named {
                    name: agent.name,
                    deleted: agent.deleted_at.is_some(),
                },
            )
        })
        .collect())
}

fn live(owner_id: i64) -> Condition {
    Agent::user_id.eq(owner_id) & Agent::deleted_at.is_null()
}

async fn named(owner_id: i64, name: &Name) -> laravel::Result<Option<Agent>> {
    Agent::query()
        .filter(live(owner_id))
        .use_write_connection()
        .filter(Agent::name_key.eq(name.key()))
        .first()
        .await
}

fn claims_of(arguments: &JsonObject) -> (bool, Claims) {
    let text = |key: &str| arguments.get(key).map(|value| value.as_str().map(str::to_owned));
    let purpose = text("purpose");
    let session = text("session");
    let well_formed = !matches!(purpose, Some(None)) && !matches!(session, Some(None));
    let purpose = purpose.flatten();
    let session = session.flatten();
    let within_limits = purpose
        .as_deref()
        .is_none_or(|value| value.chars().count() <= gate::PURPOSE_MAX_CHARS)
        && session
            .as_deref()
            .is_none_or(|value| value.chars().count() <= gate::SESSION_MAX_CHARS);
    let valid = well_formed && within_limits;
    let claims = if valid {
        Claims::from_client(purpose.as_deref(), session.as_deref())
    } else {
        Claims::default()
    };

    (valid, claims)
}

fn claim_properties(doing: &str) -> serde_json::Map<String, Value> {
    let mut properties = serde_json::Map::new();
    properties.insert(
        "purpose".to_owned(),
        json!({
            "type": "string",
            "maxLength": gate::PURPOSE_MAX_CHARS,
            "description": format!("Optional. Why you are {doing}. Shown to the user as unverified.")
        }),
    );
    properties.insert(
        "session".to_owned(),
        json!({
            "type": "string",
            "maxLength": gate::SESSION_MAX_CHARS,
            "description": "Optional. A label for your current session or task. Shown to the user as unverified."
        }),
    );
    properties
}

pub struct ListAgents {
    valid: bool,
}

impl Attempt for ListAgents {
    type Output = Vec<String>;

    fn is_valid(&self) -> bool {
        self.valid
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        match live_names(admission.user_id).await {
            Ok(names) => Finished::Succeeded(names),
            Err(_) => Finished::Failed(Failure::Internal),
        }
    }
}

impl ToolCall for ListAgents {
    const NAME: &'static str = "list_agents";
    const TITLE: &'static str = "List agents";
    const ACTION: &'static str = "see the user's agents";
    const NOTHING_DONE: &'static str = "Nothing was listed.";
    const QUIET: bool = true;

    fn describe() -> Tool {
        let input_schema = mcp::json_object(json!({
            "type": "object",
            "additionalProperties": false,
            "properties": claim_properties("listing agents")
        }));
        let output_schema = mcp::json_object(json!({
            "type": "object",
            "properties": {
                "agents": { "type": "array", "items": { "type": "string" } },
                "outcome": { "type": "string" },
                "reason": { "type": "string" }
            }
        }));
        let annotations = ToolAnnotations::new()
            .read_only(true)
            .destructive(false)
            .idempotent(true)
            .open_world(false);

        let mut tool = Tool::new(
            Self::NAME,
            "List the names of the user's agents. An agent is a bot the user keeps in OS, such as a named assistant. Pass one of these names as `agent` on any tool call to say which agent is acting. If none fits you, create one with create_agent.",
            input_schema,
        )
        .with_title(Self::TITLE)
        .with_annotations(annotations);
        tool.output_schema = Some(output_schema);
        tool
    }

    fn parse(arguments: JsonObject) -> (Claims, Self) {
        let known = arguments.keys().all(|key| key == "purpose" || key == "session");
        let (valid, claims) = claims_of(&arguments);
        let valid = known && valid;
        (if valid { claims } else { Claims::default() }, Self { valid })
    }

    fn invalid(&self) -> String {
        "OS couldn't list agents: list_agents takes no arguments besides an optional purpose and session. Nothing was listed."
            .to_owned()
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(names) => {
                let text = if names.is_empty() {
                    "The user has no agents yet. Create one with create_agent.".to_owned()
                } else {
                    format!("The user's agents: {}.", names.join(", "))
                };
                mcp::reply_ok(text, json!({ "outcome": "listed", "agents": names }))
            }
            Finished::Failed(failure) => mcp::reply_error(
                "OS couldn't list agents right now. Try again later.",
                json!({ "outcome": "not_listed", "reason": failure.reason() }),
            ),
        }
    }
}

pub struct CreateAgent {
    name: Result<Name, String>,
}

impl Attempt for CreateAgent {
    type Output = String;

    fn is_valid(&self) -> bool {
        self.name.is_ok()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let Ok(name) = self.name else {
            return Finished::Failed(Failure::InvalidInput);
        };
        match create(admission.user_id, &name, Some(admission.connection_id)).await {
            Ok(Saved::Saved(agent)) => Finished::Succeeded(agent.name),
            Ok(Saved::Duplicate(_)) => Finished::Failed(Failure::AlreadyExists),
            Ok(Saved::LimitReached(_)) => Finished::Failed(Failure::LimitReached),
            Ok(Saved::Missing) | Err(_) => Finished::Failed(Failure::Internal),
        }
    }
}

impl ToolCall for CreateAgent {
    const NAME: &'static str = "create_agent";
    const TITLE: &'static str = "Create agent";
    const ACTION: &'static str = "create agents";
    const NOTHING_DONE: &'static str = "No agent was created.";

    fn describe() -> Tool {
        let mut properties = claim_properties("creating this agent");
        properties.insert(
            "name".to_owned(),
            json!({
                "type": "string",
                "minLength": 1,
                "maxLength": NAME_MAX_CHARS,
                "description": "The agent's name, such as the name you go by. Unique among the user's agents, ignoring case."
            }),
        );
        let input_schema = mcp::json_object(json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["name"],
            "properties": properties
        }));
        let output_schema = mcp::json_object(json!({
            "type": "object",
            "properties": {
                "agent": { "type": "string" },
                "outcome": { "type": "string" },
                "reason": { "type": "string" }
            }
        }));
        let annotations = ToolAnnotations::new()
            .read_only(false)
            .destructive(false)
            .idempotent(false)
            .open_world(false);

        let mut tool = Tool::new(
            Self::NAME,
            "Add an agent to the user's list, so calls can say this agent is acting by passing its name as `agent`. Call list_agents first: if your name is already there, use it instead of creating another. Only the user can rename or delete agents, in OS.",
            input_schema,
        )
        .with_title(Self::TITLE)
        .with_annotations(annotations);
        tool.output_schema = Some(output_schema);
        tool
    }

    fn parse(arguments: JsonObject) -> (Claims, Self) {
        let known = arguments
            .keys()
            .all(|key| key == "purpose" || key == "session" || key == "name");
        let (valid_claims, claims) = claims_of(&arguments);
        let name = match arguments.get("name").map(Value::as_str) {
            _ if !known || !valid_claims => {
                Err("create_agent takes a name, and optionally a purpose and session of the right length.".to_owned())
            }
            Some(Some(raw)) => Name::parse(raw).map_err(|problem| problem.explanation("agent")),
            Some(None) | None => Err("Give the agent a name as a string.".to_owned()),
        };
        let claims = if name.is_ok() { claims } else { Claims::default() };

        (claims, Self { name })
    }

    fn invalid(&self) -> String {
        let problem = self.name.as_ref().err().map_or("", String::as_str);
        format!("OS couldn't create this agent: {problem} No agent was created.")
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(name) => mcp::reply_ok(
                format!("Created the agent “{name}”. Pass \"agent\": \"{name}\" on tool calls to say it is acting."),
                json!({ "outcome": "created", "agent": name }),
            ),
            Finished::Failed(Failure::AlreadyExists) => mcp::reply_error(
                "OS didn't create this agent: the user already has an agent with that name, ignoring case. Call list_agents and use it. No agent was created.",
                json!({ "outcome": "not_created", "reason": Failure::AlreadyExists.reason() }),
            ),
            Finished::Failed(Failure::LimitReached) => mcp::reply_error(
                "OS didn't create this agent: the user already has as many agents as this OS keeps. The user can delete agents in OS. No agent was created.",
                json!({ "outcome": "not_created", "reason": Failure::LimitReached.reason() }),
            ),
            Finished::Failed(failure) => mcp::reply_error(
                "OS couldn't create this agent right now. Try again later. No agent was created.",
                json!({ "outcome": "not_created", "reason": failure.reason() }),
            ),
        }
    }
}

pub struct Provider;

impl ServiceProvider for Provider {
    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        app.config()
            .section::<Agents>()
            .max_per_user()
            .map(|_| ())
            .map_err(|problem| laravel::Error::msg(format!("OS refuses to start: {problem}.")))
    }
}
