use std::collections::HashMap;

use laravel::model::create;
use serde::{Deserialize, Deserializer, Serialize};

use crate::capabilities::Capability;
use crate::gate::{self, Admission, Attempt, EntryId, Failure, Finished};
use crate::models::Notification;
use crate::oauth;
use crate::push::{self, Delivery, Message, Undeliverable};

pub const MESSAGE_MAX_CHARS: usize = 200;
pub const DETAILS_MAX_CHARS: usize = 10_000;

pub const fn tool_name() -> &'static str {
    Capability::SendNotification.tool()
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    pub message: String,
    #[serde(default, deserialize_with = "optional_string")]
    pub details: Option<String>,
    #[serde(default, deserialize_with = "optional_string")]
    pub purpose: Option<String>,
    #[serde(default, deserialize_with = "optional_string")]
    pub session: Option<String>,
}

fn optional_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    String::deserialize(deserializer).map(Some)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub message: String,
    pub details: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputProblem {
    Malformed,
    MessageBlank,
    MessageTooLong(usize),
    MessageForbiddenCharacters,
    DetailsTooLong(usize),
    DetailsForbiddenCharacters,
}

impl InputProblem {
    pub fn explanation(&self) -> String {
        match self {
            Self::Malformed => {
                format!(
                    "Provide a non-blank message of at most {MESSAGE_MAX_CHARS} characters and optional details of at most {DETAILS_MAX_CHARS} characters."
                )
            }
            Self::MessageBlank => "Provide a non-blank message.".to_owned(),
            Self::MessageTooLong(length) => {
                format!("Message must be at most {MESSAGE_MAX_CHARS} characters (it has {length}).")
            }
            Self::MessageForbiddenCharacters => "Message contains unsupported control characters.".to_owned(),
            Self::DetailsTooLong(length) => {
                format!("Details must be at most {DETAILS_MAX_CHARS} characters (it has {length}).")
            }
            Self::DetailsForbiddenCharacters => "Details contain unsupported control characters.".to_owned(),
        }
    }
}

impl Draft {
    pub fn parse(arguments: &Arguments) -> Result<Self, InputProblem> {
        let raw_message_len = arguments.message.chars().count();
        if raw_message_len > MESSAGE_MAX_CHARS {
            return Err(InputProblem::MessageTooLong(raw_message_len));
        }
        let message = normalize_newlines(&arguments.message);
        let message = message.trim();
        let message_len = message.chars().count();
        if message_len == 0 {
            return Err(InputProblem::MessageBlank);
        }
        if message
            .chars()
            .any(|ch| gate::is_bidi_control(ch) || (ch.is_control() && ch != '\n'))
        {
            return Err(InputProblem::MessageForbiddenCharacters);
        }

        let details = match &arguments.details {
            None => None,
            Some(raw) => {
                let raw_details_len = raw.chars().count();
                if raw_details_len > DETAILS_MAX_CHARS {
                    return Err(InputProblem::DetailsTooLong(raw_details_len));
                }
                let normalized = normalize_newlines(raw);
                if normalized.trim().is_empty() {
                    None
                } else {
                    if normalized
                        .chars()
                        .any(|ch| gate::is_bidi_control(ch) || (ch.is_control() && ch != '\n' && ch != '\t'))
                    {
                        return Err(InputProblem::DetailsForbiddenCharacters);
                    }
                    Some(normalized)
                }
            }
        };

        if arguments
            .purpose
            .as_deref()
            .is_some_and(|raw| raw.chars().count() > gate::PURPOSE_MAX_CHARS)
        {
            return Err(InputProblem::Malformed);
        }
        if arguments
            .session
            .as_deref()
            .is_some_and(|raw| raw.chars().count() > gate::SESSION_MAX_CHARS)
        {
            return Err(InputProblem::Malformed);
        }

        Ok(Self {
            message: message.to_owned(),
            details,
        })
    }
}

pub struct SendNotification {
    draft: Result<Draft, InputProblem>,
}

impl SendNotification {
    pub fn new(draft: Result<Draft, InputProblem>) -> Self {
        Self { draft }
    }
}

impl Attempt for SendNotification {
    type Output = ();

    fn capability(&self) -> Capability {
        Capability::SendNotification
    }

    fn is_valid(&self) -> bool {
        self.draft.is_ok()
    }

    async fn record(&self, entry: EntryId, user_id: i64) -> laravel::Result<()> {
        let Ok(draft) = &self.draft else {
            return Ok(());
        };

        create!(Notification {
            user_id: user_id,
            audit_entry_id: entry.0,
            message: draft.message.clone(),
            details: draft.details.clone(),
        })
        .await?;

        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let Ok(draft) = self.draft else {
            return Finished::Failed(Failure::InvalidInput);
        };

        let navigate = format!("{}/inbox/{}", oauth::issuer(), admission.entry.0);
        let message = Message {
            title: &admission.connection_name,
            body: &draft.message,
            navigate: &navigate,
        };

        match push::deliver(admission.user_id, &message, push::DELIVERY_BUDGET).await {
            Ok(Delivery::Sent) => Finished::Succeeded(()),
            Ok(Delivery::NoRecipients) => Finished::Failed(Failure::NoRecipients),
            Ok(Delivery::TimedOut) => Finished::Failed(Failure::TimedOut),
            Ok(Delivery::Unreachable) => Finished::Failed(Failure::Unreachable),
            Err(Undeliverable::NotConfigured) => Finished::Failed(Failure::NotConfigured),
            Err(Undeliverable::Unavailable) => Finished::Failed(Failure::Internal),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub message: String,
    pub has_details: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    pub message: String,
    pub details: Option<String>,
}

pub async fn summaries(owner_id: i64, entry_ids: &[i64]) -> laravel::Result<HashMap<i64, Summary>> {
    if entry_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let rows = Notification::query()
        .filter(Notification::user_id.eq(owner_id) & Notification::audit_entry_id.is_in(entry_ids.to_vec()))
        .get()
        .await?;

    Ok(rows
        .into_iter()
        .map(|row| {
            (
                row.audit_entry_id,
                Summary {
                    message: row.message,
                    has_details: row.details.is_some(),
                },
            )
        })
        .collect())
}

pub async fn detail(owner_id: i64, entry_id: i64) -> laravel::Result<Option<Detail>> {
    let row = Notification::query()
        .filter(Notification::user_id.eq(owner_id) & Notification::audit_entry_id.eq(entry_id))
        .first()
        .await?;

    Ok(row.map(|row| Detail {
        message: row.message,
        details: row.details,
    }))
}

fn normalize_newlines(raw: &str) -> String {
    raw.replace("\r\n", "\n").replace('\r', "\n")
}
