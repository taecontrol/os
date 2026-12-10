use std::collections::HashSet;

use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};

use crate::agents::{self, CreateAgent, ListAgents};
use crate::mcp::{self, Invoke, ToolCall};
use crate::models::GrantMode;
use crate::modules::ModuleKey;
use crate::names;
use crate::notifications::{self, SendNotification};
use crate::spaces::{self, ListSpaces};

pub const SPACE_ARGUMENT: &str = "space";
pub const AGENT_ARGUMENT: &str = "agent";

pub const KEY_MAX_CHARS: usize = 64;
pub const TOOL_MAX_CHARS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct CapabilityKey(&'static str);

impl CapabilityKey {
    pub const fn new(key: &'static str) -> Self {
        Self(key)
    }

    pub const fn as_str(self) -> &'static str {
        self.0
    }

    fn area(self) -> &'static str {
        self.0.split_once('.').map_or(self.0, |(area, _)| area)
    }

    fn is_well_formed(self) -> bool {
        let Some((area, action)) = self.0.split_once('.') else {
            return false;
        };
        let is_word = |part: &str| {
            part.starts_with(|ch: char| ch.is_ascii_lowercase())
                && part
                    .chars()
                    .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
        };
        self.0.len() <= KEY_MAX_CHARS && is_word(area) && is_word(action)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    Core,
    Module(ModuleKey),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Installation,
    Space,
    Discovery,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Naming {
    Required,
    Optional,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Installation,
    Space(Naming),
    Discovery,
}

#[derive(Clone, Copy)]
pub struct Tool {
    name: &'static str,
    title: &'static str,
    capability: CapabilityKey,
    owner: Owner,
    reach: Reach,
    quiet: bool,
    describe: fn() -> rmcp::model::Tool,
    invoke: Invoke,
}

impl Tool {
    fn of<T: ToolCall>(capability: CapabilityKey, owner: Owner, reach: Reach) -> Self {
        Self {
            name: T::NAME,
            title: T::TITLE,
            capability,
            owner,
            reach,
            quiet: T::QUIET,
            describe: T::describe,
            invoke: mcp::invoke::<T>,
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn title(&self) -> &'static str {
        self.title
    }

    pub const fn capability(&self) -> CapabilityKey {
        self.capability
    }

    pub const fn owner(&self) -> Owner {
        self.owner
    }

    pub const fn reach(&self) -> Reach {
        self.reach
    }

    pub const fn is_quiet(&self) -> bool {
        self.quiet
    }

    pub fn describe(&self) -> rmcp::model::Tool {
        let mut tool = (self.describe)();
        if let Reach::Space(naming) = self.reach {
            tool.input_schema = mcp::json_object(with_space_argument(&tool.input_schema, naming));
        }
        tool.input_schema = mcp::json_object(with_agent_argument(&tool.input_schema));
        tool
    }

    fn declares_argument(&self, name: &str) -> bool {
        schema_declares(&Value::Object((*((self.describe)().input_schema)).clone()), name)
    }

    pub(crate) const fn invoke(&self) -> Invoke {
        self.invoke
    }

    const fn owned_by(mut self, owner: Owner) -> Self {
        self.owner = owner;
        self
    }
}

#[derive(Clone)]
pub struct Capability {
    key: CapabilityKey,
    title: &'static str,
    settable_modes: &'static [GrantMode],
    owner: Owner,
    scope: Scope,
    discovered_through: &'static [Scope],
    tools: Vec<Tool>,
}

pub struct InstallationCapability(Capability);

pub struct SpaceCapability(Capability);

pub(crate) struct DiscoveryCapability(Capability);

impl Capability {
    pub fn installation(
        key: &'static str,
        title: &'static str,
        settable_modes: &'static [GrantMode],
    ) -> InstallationCapability {
        InstallationCapability(Self {
            key: CapabilityKey::new(key),
            title,
            settable_modes,
            owner: Owner::Core,
            scope: Scope::Installation,
            discovered_through: &[],
            tools: Vec::new(),
        })
    }

    pub fn in_spaces(key: &'static str, title: &'static str, settable_modes: &'static [GrantMode]) -> SpaceCapability {
        SpaceCapability(Self {
            key: CapabilityKey::new(key),
            title,
            settable_modes,
            owner: Owner::Core,
            scope: Scope::Space,
            discovered_through: &[],
            tools: Vec::new(),
        })
    }

    pub(crate) fn discovery(
        key: &'static str,
        title: &'static str,
        discovered_through: &'static [Scope],
    ) -> DiscoveryCapability {
        DiscoveryCapability(Self {
            key: CapabilityKey::new(key),
            title,
            settable_modes: &[],
            owner: Owner::Core,
            scope: Scope::Discovery,
            discovered_through,
            tools: Vec::new(),
        })
    }

    pub const fn key(&self) -> CapabilityKey {
        self.key
    }

    pub const fn scope(&self) -> Scope {
        self.scope
    }

    pub const fn discovered_through(&self) -> &'static [Scope] {
        self.discovered_through
    }

    pub const fn title(&self) -> &'static str {
        self.title
    }

    pub const fn settable_modes(&self) -> &'static [GrantMode] {
        self.settable_modes
    }

    pub const fn owner(&self) -> Owner {
        self.owner
    }

    pub fn tools(&self) -> &[Tool] {
        &self.tools
    }

    pub(crate) fn owned_by(mut self, owner: Owner) -> Self {
        self.owner = owner;
        for tool in &mut self.tools {
            *tool = tool.owned_by(owner);
        }
        self
    }
}

impl InstallationCapability {
    #[must_use]
    pub fn tool<T: ToolCall>(mut self) -> Self {
        let tool = Tool::of::<T>(self.0.key, self.0.owner, Reach::Installation);
        self.0.tools.push(tool);
        self
    }
}

impl SpaceCapability {
    #[must_use]
    pub fn tool<T: ToolCall>(mut self, naming: Naming) -> Self {
        let tool = Tool::of::<T>(self.0.key, self.0.owner, Reach::Space(naming));
        self.0.tools.push(tool);
        self
    }
}

impl DiscoveryCapability {
    #[must_use]
    pub(crate) fn tool<T: ToolCall>(mut self) -> Self {
        let tool = Tool::of::<T>(self.0.key, self.0.owner, Reach::Discovery);
        self.0.tools.push(tool);
        self
    }
}

impl From<InstallationCapability> for Capability {
    fn from(capability: InstallationCapability) -> Self {
        capability.0
    }
}

impl From<SpaceCapability> for Capability {
    fn from(capability: SpaceCapability) -> Self {
        capability.0
    }
}

impl From<DiscoveryCapability> for Capability {
    fn from(capability: DiscoveryCapability) -> Self {
        capability.0
    }
}

fn with_space_argument(schema: &rmcp::model::JsonObject, naming: Naming) -> Value {
    let mut schema = schema.clone();
    let description = match naming {
        Naming::Required => {
            "The id of the Space to act in. Call list_spaces to see the Spaces this connection can reach."
        }
        Naming::Optional => {
            "Optional. The id of one Space to limit this to. Leave it out to cover every Space this connection can reach. Call list_spaces to see them."
        }
    };
    let properties = schema.entry("properties").or_insert_with(|| json!({}));
    if let Value::Object(properties) = properties {
        properties.insert(
            SPACE_ARGUMENT.to_owned(),
            json!({ "type": "integer", "minimum": 1, "description": description }),
        );
    }
    if naming == Naming::Required {
        let required = schema.entry("required").or_insert_with(|| json!([]));
        if let Value::Array(required) = required {
            required.push(json!(SPACE_ARGUMENT));
        }
    }
    Value::Object(schema)
}

fn with_agent_argument(schema: &rmcp::model::JsonObject) -> Value {
    let mut schema = schema.clone();
    let properties = schema.entry("properties").or_insert_with(|| json!({}));
    if let Value::Object(properties) = properties {
        properties.insert(
            AGENT_ARGUMENT.to_owned(),
            json!({
                "type": "string",
                "minLength": 1,
                "maxLength": names::NAME_MAX_CHARS,
                "description": "Optional. The name of the user's agent that is acting, from list_agents. Shown to the user as unverified."
            }),
        );
    }
    Value::Object(schema)
}

pub struct Catalog {
    capabilities: Vec<Capability>,
}

impl Catalog {
    pub fn core() -> Vec<Capability> {
        vec![
            Capability::installation(
                notifications::SEND.as_str(),
                "Send you notifications",
                &[GrantMode::Allow],
            )
            .tool::<SendNotification>()
            .into(),
            Capability::installation(agents::CREATE.as_str(), "Create agents", &[GrantMode::Allow])
                .tool::<CreateAgent>()
                .into(),
            Capability::discovery(spaces::LIST.as_str(), "See your Spaces", &[Scope::Space])
                .tool::<ListSpaces>()
                .into(),
            Capability::discovery(
                agents::LIST.as_str(),
                "See your agents",
                &[Scope::Installation, Scope::Space],
            )
            .tool::<ListAgents>()
            .into(),
        ]
    }

    pub(crate) fn assemble(capabilities: Vec<Capability>) -> Result<Self, String> {
        let mut keys = HashSet::new();
        let mut tools = HashSet::new();
        let core_areas: HashSet<&str> = capabilities
            .iter()
            .filter(|capability| capability.owner == Owner::Core)
            .map(|capability| capability.key.area())
            .collect();

        for capability in &capabilities {
            let key = capability.key.as_str();
            if !capability.key.is_well_formed() {
                return Err(format!(
                    "capability `{key}` must be `area.action` in lowercase letters, digits, and underscores, at most {KEY_MAX_CHARS} characters"
                ));
            }
            if let Owner::Module(module) = capability.owner {
                if capability.key.area() != module.as_str() {
                    return Err(format!(
                        "capability `{key}` of module `{module}` must start with `{module}.`"
                    ));
                }
                if core_areas.contains(module.as_str()) {
                    return Err(format!("module `{module}` uses a name that belongs to Core"));
                }
            }
            if !keys.insert(key) {
                return Err(format!("capability `{key}` is declared more than once"));
            }
            if capability.tools.is_empty() {
                return Err(format!("capability `{key}` declares no tools"));
            }

            for tool in &capability.tools {
                let name = tool.name();
                if !is_well_formed_tool_name(name) {
                    return Err(format!(
                        "tool `{name}` of capability `{key}` must be 1 to {TOOL_MAX_CHARS} ASCII letters, digits, underscores, hyphens, or dots"
                    ));
                }
                for reserved in [SPACE_ARGUMENT, AGENT_ARGUMENT] {
                    if tool.declares_argument(reserved) {
                        return Err(format!(
                            "tool `{name}` of capability `{key}` declares its own `{reserved}` argument, which belongs to OS"
                        ));
                    }
                }
                if !tools.insert(name) {
                    return Err(format!("tool `{name}` is declared more than once"));
                }
                if tool.describe().name != name {
                    return Err(format!(
                        "tool `{name}` of capability `{key}` describes itself with a name other than `{name}`"
                    ));
                }
            }
        }

        Ok(Self { capabilities })
    }

    pub fn find(&self, key: &str) -> Option<&Capability> {
        self.capabilities
            .iter()
            .find(|capability| capability.key.as_str() == key)
    }

    pub fn tool(&self, name: &str) -> Option<&Tool> {
        self.tools().find(|tool| tool.name() == name)
    }

    pub fn all(&self) -> &[Capability] {
        &self.capabilities
    }

    pub fn tools(&self) -> impl Iterator<Item = &Tool> {
        self.capabilities.iter().flat_map(|capability| capability.tools.iter())
    }

    pub fn is_core_area(&self, name: &str) -> bool {
        self.capabilities
            .iter()
            .any(|capability| capability.owner == Owner::Core && capability.key.area() == name)
    }
}

pub async fn catalog() -> laravel::Result<laravel::container::Inject<Catalog>> {
    laravel::resolve::<Catalog>().await
}

fn is_well_formed_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= TOOL_MAX_CHARS
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}

fn schema_declares(root: &Value, name: &str) -> bool {
    let mut visited = HashSet::new();
    node_declares(root, root, name, &mut visited)
}

fn node_declares(root: &Value, node: &Value, name: &str, visited: &mut HashSet<String>) -> bool {
    let Some(object) = node.as_object() else {
        return false;
    };
    if object
        .get("properties")
        .and_then(Value::as_object)
        .is_some_and(|properties| properties.contains_key(name))
    {
        return true;
    }
    if object
        .get("patternProperties")
        .and_then(Value::as_object)
        .is_some_and(|patterns| patterns.keys().any(|pattern| pattern_matches(pattern, name)))
    {
        return true;
    }
    if object
        .get("required")
        .and_then(Value::as_array)
        .is_some_and(|required| required.iter().any(|item| item.as_str() == Some(name)))
    {
        return true;
    }
    if object
        .get("dependentRequired")
        .and_then(Value::as_object)
        .is_some_and(|deps| {
            deps.contains_key(name)
                || deps.values().any(|list| {
                    list.as_array()
                        .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(name)))
                })
        })
    {
        return true;
    }
    if object
        .get("dependentSchemas")
        .and_then(Value::as_object)
        .is_some_and(|deps| {
            deps.contains_key(name) || deps.values().any(|branch| node_declares(root, branch, name, visited))
        })
    {
        return true;
    }
    if object
        .get("dependencies")
        .and_then(Value::as_object)
        .is_some_and(|deps| {
            deps.contains_key(name)
                || deps.values().any(|value| match value {
                    Value::Array(items) => items.iter().any(|item| item.as_str() == Some(name)),
                    Value::Object(_) => node_declares(root, value, name, visited),
                    _ => false,
                })
        })
    {
        return true;
    }
    for key in ["allOf", "anyOf", "oneOf"] {
        if object
            .get(key)
            .and_then(Value::as_array)
            .is_some_and(|branches| branches.iter().any(|branch| node_declares(root, branch, name, visited)))
        {
            return true;
        }
    }
    for key in ["not", "if", "then", "else"] {
        if object
            .get(key)
            .is_some_and(|branch| node_declares(root, branch, name, visited))
        {
            return true;
        }
    }
    if object.contains_key("$dynamicRef") {
        return true;
    }
    if let Some(reference) = object.get("$ref").and_then(Value::as_str)
        && visited.insert(reference.to_owned())
    {
        let Some(target) = resolve_local_pointer(root, reference) else {
            return true;
        };
        if node_declares(root, target, name, visited) {
            return true;
        }
    }
    false
}

fn pattern_matches(pattern: &str, name: &str) -> bool {
    match Regex::new(pattern) {
        Ok(regex) => regex.is_match(name),
        Err(_) => true,
    }
}

fn resolve_local_pointer<'a>(root: &'a Value, reference: &str) -> Option<&'a Value> {
    if reference.is_empty() || reference == "#" {
        return Some(root);
    }
    let fragment = reference.strip_prefix('#')?;
    if !fragment.starts_with('/') {
        return None;
    }
    let pointer = decode_uri_fragment(fragment)?;
    root.pointer(&pointer)
}

fn decode_uri_fragment(fragment: &str) -> Option<String> {
    let bytes = fragment.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex_nibble(*bytes.get(index + 1)?)?;
            let low = hex_nibble(*bytes.get(index + 2)?)?;
            decoded.push((high << 4) | low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

const fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
