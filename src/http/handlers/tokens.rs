use laravel::prelude::*;
use serde_json::json;

use crate::oauth::{self, TokenError};

pub async fn store(request: Request) -> laravel::Result<Response> {
    let is_form = request
        .header("content-type")
        .and_then(|content_type| content_type.split(';').next())
        .is_some_and(|media_type| {
            media_type
                .trim()
                .eq_ignore_ascii_case("application/x-www-form-urlencoded")
        });
    if !is_form {
        return Ok(refuse(TokenError::InvalidRequest));
    }
    let body = String::from_utf8_lossy(request.content().map(AsRef::as_ref).unwrap_or_default());

    let issued = match oauth::exchange(&body).await? {
        Ok(issued) => issued,
        Err(error) => return Ok(refuse(error)),
    };
    let seconds = issued.expires_at.as_second() - laravel::now().timestamp().as_second();

    Ok(uncached(Json(json!({
        "access_token": issued.token,
        "token_type": "Bearer",
        "expires_in": seconds,
    }))))
}

fn refuse(error: TokenError) -> Response {
    uncached((StatusCode::BAD_REQUEST, Json(json!({ "error": error.code() }))))
}

fn uncached(response: impl IntoResponse) -> Response {
    response
        .into_response()
        .with_headers([("cache-control", "no-store"), ("pragma", "no-cache")])
}
