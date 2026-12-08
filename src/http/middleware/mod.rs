mod agent_authentication;
mod build_assets;
mod handle_inertia_requests;
mod mcp_origin;

pub use agent_authentication::authenticate_agent;
pub use build_assets::cache_build_assets;
pub use handle_inertia_requests::HandleInertiaRequests;
pub use mcp_origin::guard_mcp_origin;
