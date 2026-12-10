use laravel::http::{Next, Request, Response, StatusCode, middleware};
use laravel::prelude::*;

use crate::connections::{self, Refusal};
use crate::oauth;

#[middleware]
pub async fn authenticate_agent(mut request: Request, next: Next) -> Response {
    match connections::authenticate(request.bearer_token()).await {
        Ok(caller) => {
            request.headers_mut().remove(http::header::AUTHORIZATION);
            request.extensions_mut().insert(caller);
            next.run(request).await
        }
        Err(Refusal::Missing) => challenge(None),
        Err(Refusal::Invalid) => challenge(Some("invalid_token")),
        Err(Refusal::Unavailable(error)) => {
            tracing::error!(%error, "OS could not check an agent's connection");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "OS could not check this connection. Try again.",
            )
                .into_response()
        }
    }
}

fn challenge(error: Option<&str>) -> Response {
    let metadata = format!("resource_metadata=\"{}\"", oauth::resource_metadata_url());
    let header = match error {
        Some(error) => format!("Bearer {metadata}, error=\"{error}\""),
        None => format!("Bearer {metadata}"),
    };

    (StatusCode::UNAUTHORIZED, "This request needs an active OS connection.")
        .into_response()
        .with_header("www-authenticate", header)
}
