use laravel::http::{Method, Next, Request, Response, header, middleware};

const BUILD_ASSETS: &str = "/build/assets/";
const CACHED_FOREVER: &str = "public, max-age=31536000, immutable";

#[middleware]
pub async fn cache_build_assets(request: Request, next: Next) -> Response {
    let is_build_asset =
        matches!(*request.method(), Method::GET | Method::HEAD) && request.path().starts_with(BUILD_ASSETS);
    let response = next.run(request).await;

    if is_build_asset && response.status().is_success() && !response.headers().contains_key(header::CACHE_CONTROL) {
        return response.with_header(header::CACHE_CONTROL, CACHED_FOREVER);
    }

    response
}
