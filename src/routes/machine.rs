use laravel::prelude::*;

use crate::http::handlers::{discovery, tokens};
use crate::http::middleware::authenticate_agent;
use crate::mcp;

pub fn routes(route: &mut Router) {
    route.get(
        "/.well-known/oauth-protected-resource/mcp",
        discovery::protected_resource,
    );
    route.get(
        "/.well-known/oauth-authorization-server",
        discovery::authorization_server,
    );
    route.post("/oauth/token", tokens::store);
    route.post("/mcp", mcp::serve).middleware(authenticate_agent);
}
