use std::collections::HashSet;
use std::fmt;

use laravel::db::{self, values};
use laravel::model::update;
use rmcp::model::{CallToolResult, JsonObject, Tool, ToolAnnotations};
use serde::{Deserialize, Serialize};
use serde_json::json;
use unicode_normalization::UnicodeNormalization;

use crate::agents::ConnectionRow;
use crate::capabilities::{self, CapabilityKey, Catalog, Owner, Scope};
use crate::events::{self, NotesUpdated, SpacesUpdated};
use crate::gate::{self, Admission, Attempt, Claims, EntryId, Failure, Finished, GrantedSpace};
use crate::grants;
use crate::mcp::{self, ToolCall};
use crate::models::{Liveness, Space};
use crate::modules::{self, ModuleKey};

pub const LIST: CapabilityKey = CapabilityKey::new("spaces.list");
pub const NAME_MAX_CHARS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SpaceId(i64);

impl SpaceId {
    pub const fn new(id: i64) -> Self {
        Self(id)
    }

    pub const fn get(self) -> i64 {
        self.0
    }
}

impl fmt::Display for SpaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceName {
    display: String,
    key: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameProblem {
    Blank,
    TooLong,
    ForbiddenCharacters,
}

impl NameProblem {
    pub fn explanation(self) -> String {
        match self {
            Self::Blank => "Enter a name for this Space.".to_owned(),
            Self::TooLong => format!("Use {NAME_MAX_CHARS} characters or fewer."),
            Self::ForbiddenCharacters => "Use letters, numbers, spaces, and punctuation only.".to_owned(),
        }
    }
}

impl SpaceName {
    pub fn parse(raw: &str) -> Result<Self, NameProblem> {
        let composed: String = raw.nfc().collect();
        if composed
            .chars()
            .any(|ch| gate::is_bidi_control(ch) || (ch.is_control() && !ch.is_whitespace()))
        {
            return Err(NameProblem::ForbiddenCharacters);
        }

        let display = composed.split_whitespace().collect::<Vec<_>>().join(" ");
        if display.is_empty() {
            return Err(NameProblem::Blank);
        }
        if display.chars().count() > NAME_MAX_CHARS {
            return Err(NameProblem::TooLong);
        }

        let key = display.to_lowercase().nfc().collect();
        Ok(Self { display, key })
    }

    pub fn as_str(&self) -> &str {
        &self.display
    }

    pub fn key(&self) -> &str {
        &self.key
    }
}

#[derive(Clone, Debug)]
pub enum Saved {
    Saved(Space),
    Missing,
    Duplicate(String),
}

pub async fn create(owner_id: i64, name: &SpaceName) -> laravel::Result<Saved> {
    let now = laravel::now().timestamp();
    let inserted = db::table("spaces")
        .insert_or_ignore(values! {
            user_id: owner_id,
            name: name.as_str(),
            name_key: name.key(),
            created_at: now,
            updated_at: now,
        })
        .await?;
    let Some(space) = named(owner_id, name).await? else {
        return Err(laravel::Error::msg("A new Space vanished right after it was saved."));
    };

    if inserted == 1 {
        events::publish(SpacesUpdated { user_id: owner_id }).await;
        Ok(Saved::Saved(space))
    } else {
        Ok(Saved::Duplicate(space.name))
    }
}

pub async fn rename(owner_id: i64, id: i64, name: &SpaceName) -> laravel::Result<Saved> {
    let Some(space) = find(owner_id, id).await? else {
        return Ok(Saved::Missing);
    };
    if let Some(other) = named(owner_id, name).await?
        && other.id != space.id
    {
        return Ok(Saved::Duplicate(other.name));
    }

    match update!(Space::query().filter(Space::id.eq(space.id) & Space::user_id.eq(owner_id)) {
        name: name.as_str(),
        name_key: name.key(),
    })
    .await
    {
        Ok(_) => {
            events::publish(SpacesUpdated { user_id: owner_id }).await;
            Ok(find(owner_id, id).await?.map_or(Saved::Missing, Saved::Saved))
        }
        Err(error) => match named(owner_id, name).await? {
            Some(other) if other.id != space.id => Ok(Saved::Duplicate(other.name)),
            _ if is_unique_violation(&error) => Ok(Saved::Duplicate(name.as_str().to_owned())),
            _ => Err(error),
        },
    }
}

fn is_unique_violation(error: &laravel::Error) -> bool {
    let text = error.to_string().to_ascii_lowercase();
    text.contains("unique constraint") || text.contains("duplicate key") || text.contains("23505")
}

pub async fn delete(owner_id: i64, id: i64) -> laravel::Result<bool> {
    let deleted = Space::query()
        .filter(Space::id.eq(id) & Space::user_id.eq(owner_id))
        .delete()
        .await?;
    if deleted > 0 {
        events::publish(SpacesUpdated { user_id: owner_id }).await;
        events::publish(NotesUpdated { user_id: owner_id }).await;
    }

    Ok(deleted > 0)
}

pub async fn find(owner_id: i64, id: i64) -> laravel::Result<Option<Space>> {
    Space::query()
        .use_write_connection()
        .filter(Space::id.eq(id) & Space::user_id.eq(owner_id))
        .first()
        .await
}

pub async fn list(owner_id: i64) -> laravel::Result<Vec<Space>> {
    Space::query()
        .use_write_connection()
        .filter(Space::user_id.eq(owner_id))
        .order_by(Space::name_key.asc())
        .order_by(Space::id.asc())
        .get()
        .await
}

async fn named(owner_id: i64, name: &SpaceName) -> laravel::Result<Option<Space>> {
    Space::query()
        .use_write_connection()
        .filter(Space::user_id.eq(owner_id) & Space::name_key.eq(name.key()))
        .first()
        .await
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceCapability {
    pub key: &'static str,
    pub title: &'static str,
    pub on: bool,
}

pub async fn capabilities() -> laravel::Result<Vec<SpaceCapability>> {
    capabilities_among(&modules::on_keys().await?).await
}

pub async fn capabilities_among(on: &[ModuleKey]) -> laravel::Result<Vec<SpaceCapability>> {
    let catalog = capabilities::catalog().await?;

    Ok(catalog
        .all()
        .iter()
        .filter(|capability| capability.scope() == Scope::Space)
        .map(|capability| SpaceCapability {
            key: capability.key().as_str(),
            title: capability.title(),
            on: match capability.owner() {
                Owner::Core => true,
                Owner::Module(module) => on.contains(&module),
            },
        })
        .collect())
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub total: usize,
    pub open: usize,
    pub paused: bool,
}

pub async fn summary(owner_id: i64, connections: &[ConnectionRow], on: &[ModuleKey]) -> laravel::Result<Summary> {
    let (spaces, space_capabilities, space_grants) = tokio::try_join!(
        list(owner_id),
        capabilities_among(on),
        grants::space_grants(owner_id, None)
    )?;
    let paused = !space_capabilities.is_empty() && space_capabilities.iter().all(|capability| !capability.on);
    let on: HashSet<&str> = space_capabilities
        .into_iter()
        .filter(|capability| capability.on)
        .map(|capability| capability.key)
        .collect();
    let active: HashSet<i64> = connections
        .iter()
        .filter(|connection| connection.liveness() == Liveness::Active)
        .map(ConnectionRow::id)
        .collect();
    let open: HashSet<i64> = space_grants
        .into_iter()
        .filter(|grant| grant.is_reaching() && on.contains(grant.capability) && active.contains(&grant.connection_id))
        .map(|grant| grant.space_id)
        .collect();

    Ok(Summary {
        total: spaces.len(),
        open: spaces.iter().filter(|space| open.contains(&space.id)).count(),
        paused,
    })
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub id: i64,
    pub name: String,
}

impl From<Space> for Listed {
    fn from(space: Space) -> Self {
        Self {
            id: space.id,
            name: space.name,
        }
    }
}

pub async fn listed(owner_id: i64) -> laravel::Result<Vec<Listed>> {
    Ok(list(owner_id).await?.into_iter().map(Listed::from).collect())
}

pub struct ListSpaces {
    valid: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Reachable {
    id: i64,
    name: String,
    capabilities: Vec<&'static str>,
    tools: Vec<&'static str>,
}

impl Reachable {
    fn from_space(space: &GrantedSpace, catalog: &Catalog) -> Self {
        let capabilities: Vec<&'static str> = space.capabilities.iter().map(|key| key.as_str()).collect();
        let tools: Vec<&'static str> = catalog
            .all()
            .iter()
            .filter(|capability| space.capabilities.contains(&capability.key()))
            .flat_map(|capability| capability.tools().iter().map(|tool| tool.name()))
            .collect();
        Self {
            id: space.id.get(),
            name: space.name.clone(),
            capabilities,
            tools,
        }
    }
}

impl Attempt for ListSpaces {
    type Output = Vec<Reachable>;

    fn is_valid(&self) -> bool {
        self.valid
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let Ok(catalog) = capabilities::catalog().await else {
            return Finished::Failed(Failure::Internal);
        };
        Finished::Succeeded(
            admission
                .spaces()
                .iter()
                .map(|space| Reachable::from_space(space, &catalog))
                .collect(),
        )
    }
}

impl ToolCall for ListSpaces {
    const NAME: &'static str = "list_spaces";
    const TITLE: &'static str = "List Spaces";
    const ACTION: &'static str = "see the user's Spaces";
    const NOTHING_DONE: &'static str = "Nothing was listed.";

    fn describe() -> Tool {
        let input_schema = mcp::json_object(json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "purpose": {
                    "type": "string",
                    "maxLength": gate::PURPOSE_MAX_CHARS,
                    "description": "Optional. Why you are listing Spaces. Shown to the user as unverified."
                },
                "session": {
                    "type": "string",
                    "maxLength": gate::SESSION_MAX_CHARS,
                    "description": "Optional. A label for your current session or task. Shown to the user as unverified."
                }
            }
        }));
        let output_schema = mcp::json_object(json!({
            "type": "object",
            "properties": {
                "spaces": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "required": ["id", "name", "capabilities", "tools"],
                        "properties": {
                            "id": { "type": "integer" },
                            "name": { "type": "string" },
                            "capabilities": { "type": "array", "items": { "type": "string" } },
                            "tools": { "type": "array", "items": { "type": "string" } }
                        }
                    }
                },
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
            "List the user's Spaces this connection can reach, with each Space's id, name, granted capabilities, and available tools. Pass a Space's id as `space` to tools that work inside a Space.",
            input_schema,
        )
        .with_title("List Spaces")
        .with_annotations(annotations);
        tool.output_schema = Some(output_schema);
        tool
    }

    fn parse(arguments: JsonObject) -> (Claims, Self) {
        let text = |key: &str| arguments.get(key).map(|value| value.as_str().map(str::to_owned));
        let purpose = text("purpose");
        let session = text("session");
        let known = arguments.keys().all(|key| key == "purpose" || key == "session");
        let well_formed = !matches!(purpose, Some(None)) && !matches!(session, Some(None));
        let purpose = purpose.flatten();
        let session = session.flatten();
        let within_limits = purpose
            .as_deref()
            .is_none_or(|value| value.chars().count() <= gate::PURPOSE_MAX_CHARS)
            && session
                .as_deref()
                .is_none_or(|value| value.chars().count() <= gate::SESSION_MAX_CHARS);
        let valid = known && well_formed && within_limits;
        let claims = if valid {
            Claims::from_client(purpose.as_deref(), session.as_deref())
        } else {
            Claims::default()
        };

        (claims, Self { valid })
    }

    fn invalid(&self) -> String {
        "OS couldn't list Spaces: list_spaces takes no arguments besides an optional purpose and session. Nothing was listed."
            .to_owned()
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(spaces) => {
                let text = if spaces.is_empty() {
                    "This connection can't reach any Space right now.".to_owned()
                } else {
                    let lines: Vec<String> = spaces
                        .iter()
                        .map(|space| {
                            format!(
                                "- {} (id {}): {} [tools: {}]",
                                space.name,
                                space.id,
                                space.capabilities.join(", "),
                                space.tools.join(", ")
                            )
                        })
                        .collect();
                    format!("This connection can reach these Spaces:\n{}", lines.join("\n"))
                };
                mcp::reply_ok(text, json!({ "outcome": "listed", "spaces": spaces }))
            }
            Finished::Failed(failure) => mcp::reply_error(
                "OS couldn't list Spaces right now. Try again later.",
                json!({ "outcome": "not_listed", "reason": failure.reason() }),
            ),
        }
    }
}
