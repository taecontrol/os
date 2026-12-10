use std::collections::HashMap;

use laravel::db::{self, col};
use laravel::model::create;
use rmcp::model::{CallToolResult, JsonObject, Tool, ToolAnnotations};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use crate::capabilities::CapabilityKey;
use crate::gate::{self, Admission, Attempt, Claims, EntryId, Failure, Finished};
use crate::mcp::{self, ToolCall};
use crate::models::Notification;
use crate::oauth;
use crate::push::{self, Delivery, Message, Undeliverable};

pub const SEND: CapabilityKey = CapabilityKey::new("notifications.send");
pub const MESSAGE_MAX_CHARS: usize = 200;
pub const DETAILS_MAX_CHARS: usize = 10_000;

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

        let navigate = match admission.entry {
            Some(entry) => format!("{}/inbox/{}", oauth::issuer(), entry.0),
            None => format!("{}/inbox", oauth::issuer()),
        };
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

impl ToolCall for SendNotification {
    const NAME: &'static str = "send_notification";
    const TITLE: &'static str = "Send notification";
    const ACTION: &'static str = "send notifications";
    const NOTHING_DONE: &'static str = "Nothing was sent.";

    fn describe() -> Tool {
        let input_schema = mcp::json_object(json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["message"],
            "properties": {
                "message": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": MESSAGE_MAX_CHARS,
                    "description": "Non-blank plain text shown on the phone and in the user's Inbox."
                },
                "details": {
                    "type": "string",
                    "maxLength": DETAILS_MAX_CHARS,
                    "description": "Optional Markdown shown when the user opens this notification in OS."
                },
                "purpose": {
                    "type": "string",
                    "maxLength": gate::PURPOSE_MAX_CHARS,
                    "description": "Optional. Why you are sending this. Shown to the user as unverified."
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
            "required": ["outcome"],
            "properties": {
                "outcome": {
                    "type": "string",
                    "enum": ["sent", "not_sent", "refused", "invalid"]
                },
                "reason": {
                    "type": "string"
                }
            }
        }));

        let annotations = ToolAnnotations::new()
            .read_only(false)
            .destructive(false)
            .idempotent(false)
            .open_world(true);

        let mut tool = Tool::new(
            Self::NAME,
            "Send a notification to the user's phones. The notification's title is always this connection's name. Put the short alert in message, and put longer context in details as Markdown.",
            input_schema,
        )
        .with_title("Send notification")
        .with_annotations(annotations);
        tool.output_schema = Some(output_schema);
        tool
    }

    fn parse(arguments: JsonObject) -> (Claims, Self) {
        match serde_json::from_value::<Arguments>(Value::Object(arguments)) {
            Ok(parsed) => (
                Claims::from_client(parsed.purpose.as_deref(), parsed.session.as_deref()),
                Self::new(Draft::parse(&parsed)),
            ),
            Err(_) => (Claims::default(), Self::new(Err(InputProblem::Malformed))),
        }
    }

    fn invalid(&self) -> String {
        let detail = self
            .draft
            .as_ref()
            .err()
            .unwrap_or(&InputProblem::Malformed)
            .explanation();
        format!("OS didn't send this notification: {detail} Nothing was sent.")
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(()) => mcp::reply_ok(
                "Sent to the user's phone.",
                json!({
                    "outcome": "sent",
                }),
            ),
            Finished::Failed(failure) => mcp::reply_error(
                failure_text(failure),
                json!({
                    "outcome": "not_sent",
                    "reason": failure.reason(),
                }),
            ),
        }
    }
}

const fn failure_text(failure: Failure) -> &'static str {
    match failure {
        Failure::NoRecipients => {
            "OS saved this notification in the user's Inbox, but no phone has notifications turned on, so it reached no phone."
        }
        Failure::NotConfigured => {
            "Notifications aren't set up on this OS installation. The notification is in the user's Inbox."
        }
        Failure::TimedOut => {
            "OS couldn't confirm that the push service accepted this notification, so it may still arrive. The notification is in the user's Inbox."
        }
        Failure::Unreachable => "OS couldn't reach any of the user's phones. The notification is in the user's Inbox.",
        Failure::InvalidInput => "OS didn't send this notification because the input was invalid.",
        Failure::NotFound
        | Failure::VersionConflict
        | Failure::AlreadyExists
        | Failure::LimitReached
        | Failure::Internal => {
            "OS ran into an internal problem while sending this notification. The notification is in the user's Inbox."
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

    let rows: Vec<(i64, String, bool)> = db::table("notifications")
        .select((
            "audit_entry_id",
            "message",
            db::raw!("details IS NOT NULL").alias("has_details"),
        ))
        .filter(col("user_id").eq(owner_id) & col("audit_entry_id").is_in(entry_ids.to_vec()))
        .get()
        .await?;

    Ok(rows
        .into_iter()
        .map(|(audit_entry_id, message, has_details)| (audit_entry_id, Summary { message, has_details }))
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
