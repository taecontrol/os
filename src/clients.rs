use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::config::clients::AllowedClients;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "kebab-case")]
pub enum Client {
    ClaudeAi,
    ClaudeCode,
    Codex,
    Cursor,
}

#[derive(Serialize)]
pub struct Listing {
    key: &'static str,
    name: &'static str,
    allowed: bool,
}

pub enum Callback<'a> {
    Web(&'static str),
    ThisComputer(&'a str),
}

impl Client {
    const CATALOG: [Self; 4] = [Self::ClaudeAi, Self::ClaudeCode, Self::Codex, Self::Cursor];

    pub fn catalog() -> Vec<Listing> {
        Self::CATALOG
            .into_iter()
            .map(|client| Listing {
                key: client.key(),
                name: client.name(),
                allowed: client.is_allowed(),
            })
            .collect()
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::CATALOG.into_iter().find(|client| client.id() == id)
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::ClaudeAi => "https://claude.ai/oauth/mcp-oauth-client-metadata",
            Self::ClaudeCode => "https://claude.ai/oauth/claude-code-client-metadata",
            Self::Codex => "https://chatgpt.com/oauth/codex/client.json",
            Self::Cursor => "https://cursor.com/oauth/mcp-client.json",
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::ClaudeAi => "claude-ai",
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Cursor => "cursor",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::ClaudeAi => "Claude",
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
        }
    }

    pub fn is_allowed(self) -> bool {
        let config = laravel::config();
        config
            .section::<AllowedClients>()
            .keys
            .iter()
            .any(|key| key.trim() == self.key())
    }

    pub fn callback(self, redirect_uri: &str) -> Option<Callback<'_>> {
        match self {
            Self::ClaudeAi => {
                (redirect_uri == "https://claude.ai/api/mcp/auth_callback").then_some(Callback::Web("claude.ai"))
            }
            Self::ClaudeCode | Self::Codex => loopback(redirect_uri).map(Callback::ThisComputer),
            Self::Cursor => matches!(
                redirect_uri,
                "https://www.cursor.com/agents/mcp/oauth/callback" | "https://www.cursor.com/bot/mcp/oauth/callback"
            )
            .then_some(Callback::Web("www.cursor.com")),
        }
    }
}

fn loopback(redirect_uri: &str) -> Option<&str> {
    let (authority, path) = redirect_uri.strip_prefix("http://")?.split_once('/')?;
    let (host, port) = authority
        .split_once(':')
        .map_or((authority, None), |(host, port)| (host, Some(port)));

    let is_loopback_host = matches!(host, "localhost" | "127.0.0.1");
    let is_port = port.is_none_or(|port| {
        port.bytes().all(|byte| byte.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|port| port > 0)
    });

    (path == "callback" && is_loopback_host && is_port).then_some(authority)
}
