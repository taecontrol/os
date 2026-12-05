use std::collections::HashSet;

use serde::Serialize;

use crate::mcp::{self, Invoke, ToolCall};
use crate::models::GrantMode;
use crate::modules::ModuleKey;
use crate::notifications::{self, SendNotification};

pub const KEY_MAX_CHARS: usize = 64;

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

#[derive(Clone, Copy)]
pub struct Capability {
    key: CapabilityKey,
    title: &'static str,
    settable_modes: &'static [GrantMode],
    owner: Owner,
    tool: &'static str,
    describe: fn() -> rmcp::model::Tool,
    invoke: Invoke,
}

impl Capability {
    pub fn tool<T: ToolCall>(key: &'static str, title: &'static str, settable_modes: &'static [GrantMode]) -> Self {
        Self {
            key: CapabilityKey::new(key),
            title,
            settable_modes,
            owner: Owner::Core,
            tool: T::NAME,
            describe: T::describe,
            invoke: mcp::invoke::<T>,
        }
    }

    pub const fn key(&self) -> CapabilityKey {
        self.key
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

    pub const fn tool_name(&self) -> &'static str {
        self.tool
    }

    pub fn describe(&self) -> rmcp::model::Tool {
        (self.describe)()
    }

    pub(crate) const fn invoke(&self) -> Invoke {
        self.invoke
    }

    pub(crate) const fn owned_by(mut self, owner: Owner) -> Self {
        self.owner = owner;
        self
    }
}

pub struct Catalog {
    capabilities: Vec<Capability>,
}

impl Catalog {
    pub fn core() -> Vec<Capability> {
        vec![Capability::tool::<SendNotification>(
            notifications::SEND.as_str(),
            "Send you notifications",
            &[GrantMode::Allow],
        )]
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
            if !tools.insert(capability.tool) {
                return Err(format!("tool `{}` is declared more than once", capability.tool));
            }
            if capability.describe().name != capability.tool {
                return Err(format!(
                    "capability `{key}` describes its tool with a name other than `{}`",
                    capability.tool
                ));
            }
        }

        Ok(Self { capabilities })
    }

    pub fn find(&self, key: &str) -> Option<&Capability> {
        self.capabilities
            .iter()
            .find(|capability| capability.key.as_str() == key)
    }

    pub fn by_tool(&self, tool: &str) -> Option<&Capability> {
        self.capabilities.iter().find(|capability| capability.tool == tool)
    }

    pub fn all(&self) -> &[Capability] {
        &self.capabilities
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
