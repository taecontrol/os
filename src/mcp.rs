use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, LazyLock};

use laravel::axum::body::Body;
use laravel::http::{Request, Response};
use rmcp::ErrorData;
use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, JsonObject, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tower_service::Service;

use crate::agents;
use crate::capabilities::{self, AGENT_ARGUMENT, Reach, Tool as CatalogTool};
use crate::connections::AuthenticatedConnection;
use crate::gate::{self, Attempt, Claims, Finished, Gated, Refusal, Signature, Target, Unavailable};
use crate::oauth;

type ScopedJob = Pin<Box<dyn Future<Output = ()> + Send>>;

pub(crate) type Invoke = fn(
    AuthenticatedConnection,
    CatalogTool,
    Option<JsonObject>,
) -> Pin<Box<dyn Future<Output = Result<CallToolResult, Unavailable>> + Send>>;

pub trait ToolCall: Attempt + Sync + Sized {
    const NAME: &'static str;
    const TITLE: &'static str;
    const ACTION: &'static str;
    const NOTHING_DONE: &'static str;
    const QUIET: bool = false;

    fn describe() -> Tool;

    fn parse(arguments: JsonObject) -> (Claims, Self);

    fn invalid(&self) -> String;

    fn finished(finished: Finished<Self::Output>) -> CallToolResult;
}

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

enum Dispatch {
    Unknown,
    Answered(Result<CallToolResult, Unavailable>),
}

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
        let caller = caller_of(&context)?;
        let scope = scope_of(&context)?;
        let visible = scope
            .run(async move { gate::visible(&caller).await })
            .await?
            .map_err(|_| {
                ErrorData::internal_error(
                    "OS couldn't check this connection's permissions. Try again later.",
                    None,
                )
            })?;

        Ok(ListToolsResult {
            tools: visible.iter().map(CatalogTool::describe).collect(),
            ..ListToolsResult::default()
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let caller = caller_of(&context)?;
        let scope = scope_of(&context)?;
        let name = request.name.to_string();
        let arguments = request.arguments;
        let tool = name.clone();

        let dispatch = scope
            .run(async move {
                let catalog = capabilities::catalog().await.map_err(|error| {
                    tracing::error!(%error, "OS could not load its capability catalog");
                    Unavailable
                })?;
                let Some(tool) = catalog.tool(&tool).copied() else {
                    return Ok(Dispatch::Unknown);
                };
                Ok(Dispatch::Answered((tool.invoke())(caller, tool, arguments).await))
            })
            .await?;

        match dispatch {
            Ok(Dispatch::Unknown) => Err(ErrorData::invalid_params(format!("Unknown tool: {name}"), None)),
            Ok(Dispatch::Answered(Ok(result))) => Ok(CallToolResponse::Complete(result)),
            Ok(Dispatch::Answered(Err(Unavailable))) | Err(Unavailable) => Err(ErrorData::internal_error(
                "OS couldn't check this connection's permission or record the request, so it did nothing. Try again later.",
                None,
            )),
        }
    }
}

pub(crate) fn invoke<T: ToolCall>(
    caller: AuthenticatedConnection,
    tool: CatalogTool,
    arguments: Option<JsonObject>,
) -> Pin<Box<dyn Future<Output = Result<CallToolResult, Unavailable>> + Send>> {
    Box::pin(async move {
        let mut arguments = arguments.unwrap_or_default();
        let target = Target::of(tool.reach(), &mut arguments);
        let signature = Signature::of(&mut arguments);
        let (claims, attempt) = T::parse(arguments);
        let invalid = if signature == Signature::Malformed {
            Some(format!(
                "OS couldn't accept this request: `agent` must be the name of one of the user's agents, as text. {} Call list_agents to see the names.",
                T::NOTHING_DONE
            ))
        } else {
            (!attempt.is_valid()).then(|| attempt.invalid())
        };
        let gated = gate::run(&caller, &tool, target, signature, claims, attempt).await?;

        Ok(match gated {
            Gated::Refused(Refusal::UnknownAgent) => {
                let valid_names = agents::live_names(caller.user_id()).await.map_err(|error| {
                    tracing::error!(%error, "OS could not read agent names for a refusal");
                    Unavailable
                })?;
                reply_error(
                    unknown_agent_text::<T>(&valid_names),
                    json!({
                        "outcome": "refused",
                        "reason": Refusal::UnknownAgent.reason(),
                        "field": AGENT_ARGUMENT,
                        "valid_names": valid_names,
                    }),
                )
            }
            Gated::Refused(refusal) => reply_error(
                refusal_text::<T>(refusal, tool.reach()),
                json!({
                    "outcome": "refused",
                    "reason": refusal.reason(),
                }),
            ),
            Gated::InvalidInput => reply_error(
                invalid.unwrap_or_else(|| format!("OS couldn't accept this request. {}", T::NOTHING_DONE)),
                json!({
                    "outcome": "invalid",
                    "reason": "invalid_input",
                }),
            ),
            Gated::Finished(finished) => T::finished(finished),
        })
    })
}

pub fn json_object(value: Value) -> Arc<JsonObject> {
    match value {
        Value::Object(map) => Arc::new(map),
        _ => Arc::new(JsonObject::new()),
    }
}

pub fn reply_ok(text: impl Into<String>, structured: Value) -> CallToolResult {
    reply_blocks(vec![ContentBlock::text(text)], structured)
}

pub fn reply_blocks(blocks: Vec<ContentBlock>, structured: Value) -> CallToolResult {
    let mut result = CallToolResult::success(blocks);
    result.structured_content = Some(structured);
    result
}

pub fn reply_error(text: impl Into<String>, structured: Value) -> CallToolResult {
    let mut result = CallToolResult::error(vec![ContentBlock::text(text)]);
    result.structured_content = Some(structured);
    result
}

fn unknown_agent_text<T: ToolCall>(valid_names: &[String]) -> String {
    let nothing_done = T::NOTHING_DONE;
    if valid_names.is_empty() {
        return format!(
            "OS refused this request: `agent` names none of the user's agents, and the user has no agents yet. {nothing_done} Create one with create_agent, or leave `agent` out."
        );
    }
    format!(
        "OS refused this request: `agent` names none of the user's agents. {nothing_done} Use one of these names: {}. If none is you, create one with create_agent.",
        valid_names.join(", ")
    )
}

fn refusal_text<T: ToolCall>(refusal: Refusal, reach: Reach) -> String {
    let nothing_done = T::NOTHING_DONE;
    match (refusal, reach) {
        (Refusal::NotGranted | Refusal::DeniedByGrant, Reach::Space(_)) => {
            return format!(
                "OS refused this request: this connection isn't allowed to {} in that Space, or that Space isn't one it can reach. {nothing_done} Call list_spaces to see the Spaces this connection can reach and their ids.",
                T::ACTION
            );
        }
        (Refusal::NotGranted | Refusal::DeniedByGrant, Reach::Discovery) => {
            return format!(
                "OS refused this request: this connection can't reach any Space yet. {nothing_done} The user can give it access to a Space in OS."
            );
        }
        _ => {}
    }
    match refusal {
        Refusal::ApprovalUnavailable => format!(
            "OS refused this request: it needs the user's approval, and OS can't ask for approval yet. {nothing_done}"
        ),
        Refusal::ConnectionRevoked => format!("OS refused this request: this connection was revoked. {nothing_done}"),
        Refusal::ConnectionExpired => format!("OS refused this request: this connection has expired. {nothing_done}"),
        Refusal::ClientBlocked => {
            format!("OS refused this request: this app isn't allowed on this OS right now. {nothing_done}")
        }
        Refusal::NotGranted | Refusal::DeniedByGrant => format!(
            "OS refused this request: this connection isn't allowed to {}. {nothing_done} The user can allow it in OS.",
            T::ACTION
        ),
        Refusal::UnknownAgent => unknown_agent_text::<T>(&[]),
        Refusal::ModuleOff => format!(
            "OS refused this request: the person who runs this OS has turned this off for now. {nothing_done} The user's permissions and data are kept, and it works again once it's turned back on."
        ),
    }
}

fn caller_of(context: &RequestContext<RoleServer>) -> Result<AuthenticatedConnection, ErrorData> {
    context
        .extensions
        .get::<http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<AuthenticatedConnection>())
        .cloned()
        .ok_or_else(|| ErrorData::internal_error("This request has no authenticated caller.", None))
}

fn scope_of(context: &RequestContext<RoleServer>) -> Result<AppScope, ErrorData> {
    context
        .extensions
        .get::<http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<AppScope>())
        .cloned()
        .ok_or_else(|| ErrorData::internal_error("This request has no application scope.", None))
}
