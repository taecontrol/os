use std::sync::{Arc, LazyLock};

use laravel::axum::body::Body;
use laravel::http::{Request, Response};
use rmcp::ErrorData;
use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, Implementation, ListToolsResult, PaginatedRequestParams,
    ServerCapabilities, ServerConfig,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tower_service::Service;

use crate::agents::Agent;
use crate::oauth;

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

pub async fn serve(request: Request) -> Response {
    let mut service = SERVICE.clone();
    let response = match service.call(request.into_http()).await {
        Ok(response) => response,
        Err(never) => match never {},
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
        agent_of(&context)?;

        Ok(ListToolsResult::default())
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        agent_of(&context)?;

        Err(ErrorData::invalid_params(
            format!("Unknown tool: {}", request.name),
            None,
        ))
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
