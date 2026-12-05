use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, LazyLock};

use laravel::axum::body::Body;
use laravel::http::{Request, Response};
use rmcp::ErrorData;
use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, JsonObject, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tower_service::Service;

use crate::agents::Agent;
use crate::capabilities::Capability;
use crate::gate::{self, Claims, Failure, Finished, Gated, Refusal};
use crate::notifications::{
    self, Arguments, DETAILS_MAX_CHARS, Draft, InputProblem, MESSAGE_MAX_CHARS, SendNotification,
};
use crate::oauth;

type ScopedJob = Pin<Box<dyn Future<Output = ()> + Send>>;

#[derive(Clone)]
struct AppScope {
    sender: mpsc::UnboundedSender<ScopedJob>,
}

impl AppScope {
    async fn run<F, T>(&self, future: F) -> Result<T, ErrorData>
    where
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        let job: ScopedJob = Box::pin(async move {
            let _ = tx.send(future.await);
        });
        self.sender
            .send(job)
            .map_err(|_| ErrorData::internal_error("The request context closed before the tool ran.", None))?;

        rx.await
            .map_err(|_| ErrorData::internal_error("The tool stopped before returning a result.", None))
    }
}

static SERVICE: LazyLock<StreamableHttpService<Tools, NeverSessionManager>> = LazyLock::new(|| {
    let issuer = oauth::issuer();
    let origin = explicit_origin(&issuer);
    let host = http::Uri::try_from(issuer.as_str())
        .ok()
        .and_then(|uri| uri.host().map(str::to_owned))
        .unwrap_or_default();

    StreamableHttpService::new(
        || Ok(Tools),
        Arc::new(NeverSessionManager::default()),
        StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_sse_keep_alive(None)
            .with_allowed_hosts([host])
            .with_allowed_origins([origin]),
    )
});

pub async fn serve(mut request: Request) -> Response {
    let (sender, mut receiver) = mpsc::unbounded_channel::<ScopedJob>();
    request.extensions_mut().insert(AppScope { sender });

    let mut service = SERVICE.clone();
    let call = service.call(request.into_http());
    let response = tokio::select! {
        result = call => match result {
            Ok(response) => response,
            Err(never) => match never {},
        },
        never = async {
            while let Some(job) = receiver.recv().await {
                job.await;
            }
            std::future::pending().await
        } => never,
    };

    Response::from_http(response.map(Body::new))
}

pub fn is_own_origin(origin: &str) -> bool {
    explicit_origin(origin).eq_ignore_ascii_case(&explicit_origin(&oauth::issuer()))
}

fn explicit_origin(url: &str) -> String {
    let Ok(uri) = http::Uri::try_from(url) else {
        return String::new();
    };
    let (Some(scheme), Some(host)) = (uri.scheme_str(), uri.host()) else {
        return String::new();
    };
    let port = uri.port_u16().unwrap_or(if scheme == "https" { 443 } else { 80 });

    format!("{scheme}://{host}:{port}")
}

pub struct Tools;

impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("OS", env!("CARGO_PKG_VERSION")))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let agent = agent_of(&context)?;
        let scope = scope_of(&context)?;
        let visible = scope
            .run(async move { gate::visible(&agent).await })
            .await?
            .map_err(|_| {
                ErrorData::internal_error(
                    "OS couldn't check this connection's permissions. Try again later.",
                    None,
                )
            })?;

        let tools = visible
            .into_iter()
            .map(|capability| match capability {
                Capability::SendNotification => send_notification_tool(),
            })
            .collect();

        Ok(ListToolsResult {
            tools,
            ..ListToolsResult::default()
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let agent = agent_of(&context)?;
        let scope = scope_of(&context)?;
        let Some(capability) = Capability::from_tool(&request.name) else {
            return Err(ErrorData::invalid_params(
                format!("Unknown tool: {}", request.name),
                None,
            ));
        };

        match capability {
            Capability::SendNotification => {
                let arguments = request.arguments;
                scope
                    .run(async move { call_send_notification(&agent, arguments).await })
                    .await?
            }
        }
    }
}

async fn call_send_notification(agent: &Agent, arguments: Option<JsonObject>) -> Result<CallToolResponse, ErrorData> {
    let raw_value = Value::Object(arguments.unwrap_or_default());
    let (claims, draft) = match serde_json::from_value::<Arguments>(raw_value) {
        Ok(parsed) => {
            let claims = Claims::from_client(parsed.purpose.as_deref(), parsed.session.as_deref());
            let draft = Draft::parse(&parsed);
            (claims, draft)
        }
        Err(_) => (Claims::default(), Err(InputProblem::Malformed)),
    };

    let problem = draft.as_ref().err().cloned();
    let gated = gate::run(agent, claims, SendNotification::new(draft))
        .await
        .map_err(|_| {
            ErrorData::internal_error(
                "OS couldn't check this connection's permission or record the request, so it did nothing. Try again later.",
                None,
            )
        })?;

    let result = match gated {
        Gated::Refused(refusal) => tool_error(
            refusal_text(refusal),
            json!({
                "outcome": "refused",
                "reason": refusal.reason(),
            }),
        ),
        Gated::InvalidInput => {
            let detail = problem.unwrap_or(InputProblem::Malformed).explanation();
            tool_error(
                format!("OS didn't send this notification: {detail} Nothing was sent."),
                json!({
                    "outcome": "invalid",
                    "reason": "invalid_input",
                }),
            )
        }
        Gated::Finished(Finished::Succeeded(())) => tool_ok(
            "Sent to the user's phone.",
            json!({
                "outcome": "sent",
            }),
        ),
        Gated::Finished(Finished::Failed(failure)) => tool_error(
            failure_text(failure),
            json!({
                "outcome": "not_sent",
                "reason": failure.reason(),
            }),
        ),
    };

    Ok(CallToolResponse::Complete(result))
}

fn send_notification_tool() -> Tool {
    let input_schema = json_object(json!({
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
                "maxLength": 200,
                "description": "Optional. Why you are sending this. Shown to the user as unverified."
            },
            "session": {
                "type": "string",
                "maxLength": 128,
                "description": "Optional. A label for your current session or task. Shown to the user as unverified."
            }
        }
    }));

    let output_schema = json_object(json!({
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
        notifications::tool_name(),
        "Send a notification to the user's phones. The notification's title is always this connection's name. Put the short alert in message, and put longer context in details as Markdown.",
        input_schema,
    )
    .with_title("Send notification")
    .with_annotations(annotations);
    tool.output_schema = Some(output_schema);
    tool
}

fn json_object(value: Value) -> Arc<JsonObject> {
    match value {
        Value::Object(map) => Arc::new(map),
        _ => Arc::new(JsonObject::new()),
    }
}

fn tool_ok(text: impl Into<String>, structured: Value) -> CallToolResult {
    let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
    result.structured_content = Some(structured);
    result
}

fn tool_error(text: impl Into<String>, structured: Value) -> CallToolResult {
    let mut result = CallToolResult::error(vec![ContentBlock::text(text)]);
    result.structured_content = Some(structured);
    result
}

const fn refusal_text(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::ApprovalUnavailable => {
            "OS refused this request: it needs the user's approval, and OS can't ask for approval yet. Nothing was sent."
        }
        Refusal::ConnectionRevoked => "OS refused this request: this connection was revoked. Nothing was sent.",
        Refusal::ConnectionExpired => "OS refused this request: this connection has expired. Nothing was sent.",
        Refusal::ClientBlocked => {
            "OS refused this request: this app isn't allowed on this OS right now. Nothing was sent."
        }
        Refusal::NotGranted | Refusal::DeniedByGrant => {
            "OS refused this request: this connection isn't allowed to send notifications. Nothing was sent. The user can allow it in OS."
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
        Failure::Internal => {
            "OS ran into an internal problem while sending this notification. The notification is in the user's Inbox."
        }
    }
}

fn agent_of(context: &RequestContext<RoleServer>) -> Result<Agent, ErrorData> {
    context
        .extensions
        .get::<http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<Agent>())
        .cloned()
        .ok_or_else(|| ErrorData::internal_error("This request has no authenticated agent.", None))
}

fn scope_of(context: &RequestContext<RoleServer>) -> Result<AppScope, ErrorData> {
    context
        .extensions
        .get::<http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<AppScope>())
        .cloned()
        .ok_or_else(|| ErrorData::internal_error("This request has no application scope.", None))
}
