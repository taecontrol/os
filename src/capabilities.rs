use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::models::GrantMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum)]
pub enum Capability {
    #[serde(rename = "notifications.send")]
    SendNotification,
}

impl Capability {
    pub const CATALOG: [Self; 1] = [Self::SendNotification];

    pub const fn key(self) -> &'static str {
        match self {
            Self::SendNotification => "notifications.send",
        }
    }

    pub const fn tool(self) -> &'static str {
        match self {
            Self::SendNotification => "send_notification",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::SendNotification => "Send you notifications",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::CATALOG.into_iter().find(|capability| capability.key() == key)
    }

    pub fn from_tool(tool: &str) -> Option<Self> {
        Self::CATALOG.into_iter().find(|capability| capability.tool() == tool)
    }

    pub const fn settable_modes(self) -> &'static [GrantMode] {
        match self {
            Self::SendNotification => &[GrantMode::Allow],
        }
    }
}
