use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::agents;
use crate::clients::Callback;
use crate::models::{Liveness, User};
use crate::oauth::{AuthorizationRequest, Refusal};

pub const LIFETIMES: [i16; 3] = [7, 30, 90];
pub const DEFAULT_LIFETIME: i16 = 90;
pub const NAME_LENGTH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
enum Choice {
    Approve,
    Deny,
}

#[laravel::input]
struct Decision {
    account: i64,
    decision: Choice,
    name: Option<String>,
    lifetime: Option<i16>,
}

#[derive(Serialize)]
#[serde(tag = "kind", content = "label", rename_all = "camelCase")]
enum Destination<'a> {
    Web(&'a str),
    ThisComputer(&'a str),
}

pub async fn create(Authenticated(user): Authenticated<User>, request: Request) -> laravel::Result<Response> {
    match AuthorizationRequest::parse(request.uri().query().unwrap_or_default()) {
        Ok(authorization) => Ok(consent(&user, &authorization).await?.into_response()),
        Err(Refusal::Local) => Ok(refused().into_response()),
        Err(Refusal::Redirect(url)) => Ok(inertia::location(url)?.into_response()),
    }
}

pub async fn store(Authenticated(user): Authenticated<User>, request: Request) -> laravel::Result<Response> {
    let body = String::from_utf8_lossy(request.content().map(AsRef::as_ref).unwrap_or_default());
    let authorization = match AuthorizationRequest::parse(&body) {
        Ok(authorization) => authorization,
        Err(Refusal::Local) => return Ok(refused().into_response()),
        Err(Refusal::Redirect(url)) => return Ok(see_other(url)),
    };
    let ask_again = see_other(format!("{}?{}", route!(create)?, authorization.query()));

    let Ok(decision) = request.parse::<Decision>() else {
        return Ok(ask_again);
    };
    if decision.account != user.id {
        return Ok(ask_again);
    }
    if decision.decision == Choice::Deny {
        return Ok(see_other(authorization.deny()));
    }

    let name = decision
        .name
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty() && name.chars().count() <= NAME_LENGTH);
    let lifetime = decision.lifetime.filter(|lifetime| LIFETIMES.contains(lifetime));
    let (Some(name), Some(lifetime)) = (name, lifetime) else {
        return Ok(ask_again);
    };

    Ok(see_other(authorization.approve(user.id, &name, lifetime).await?))
}

async fn consent(user: &User, authorization: &AuthorizationRequest) -> laravel::Result<Page> {
    let client = authorization.client();
    let destination = match authorization.callback() {
        Callback::Web(host) => Destination::Web(host),
        Callback::ThisComputer(authority) => Destination::ThisComputer(authority),
    };
    let names_in_use: Vec<String> = agents::connections(user.id, laravel::now().timestamp())
        .await?
        .into_iter()
        .filter(|row| row.liveness() == Liveness::Active)
        .map(|row| row.name().to_owned())
        .collect();

    Ok(inertia::render(
        "oauth/Consent",
        props! {
            client => client.name(),
            clientKey => client.key(),
            person => &user.name,
            email => &user.email,
            destination => destination,
            name => client.name(),
            lifetimes => LIFETIMES,
            defaultLifetime => DEFAULT_LIFETIME,
            nameLength => NAME_LENGTH,
            namesInUse => names_in_use,
            action => route!(store)?,
            account => user.id,
            csrfToken => laravel::session::csrf_token()?,
            fields => authorization.fields(),
        },
    ))
}

fn refused() -> Page {
    inertia::render("oauth/Refused", props! {}).with_status(StatusCode::BAD_REQUEST)
}

fn see_other(url: String) -> Response {
    Redirect::to(url).status(StatusCode::SEE_OTHER).into_response()
}
