use laravel::http::{Next, Request, Response, StatusCode, middleware};
use laravel::prelude::*;

use crate::mcp;

#[middleware]
pub async fn guard_mcp_origin(request: Request, next: Next) -> Response {
    let is_foreign = request
        .header("origin")
        .is_some_and(|origin| !mcp::is_own_origin(origin));

    if request.path() == "/mcp" && is_foreign {
        return (StatusCode::FORBIDDEN, "This origin can't reach OS's MCP endpoint.").into_response();
    }

    next.run(request).await
}
