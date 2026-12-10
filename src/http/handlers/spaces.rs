use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::{ValidRequest, invalid};
use serde_json::json;

use crate::connections;
use crate::events::Changes;
use crate::grants;
use crate::http::handlers::space_grants;
use crate::models::User;
use crate::spaces::{self, Saved, SpaceName};

#[laravel::input]
#[validate(authenticated)]
pub struct SpaceForm {
    name: Option<String>,
}

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    screen(&user, None).await
}

pub async fn show(Authenticated(user): Authenticated<User>, Params(id): Params<i64>) -> laravel::Result<Page> {
    if spaces::find(user.id, id).await?.is_none() {
        laravel::abort!(404);
    }

    screen(&user, Some(id)).await
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    input: ValidRequest<SpaceForm>,
) -> laravel::Result<Response> {
    let json = space_grants::wants_json(input.request());
    let name = named(input.name.as_deref())?;

    match spaces::create(user.id, &name).await? {
        Saved::Saved(space) if json => {
            Ok((StatusCode::CREATED, Json(json!({ "id": space.id, "name": space.name }))).into_response())
        }
        Saved::Saved(space) => Ok(Redirect::to(format!("/spaces/{}", space.id)).into_response()),
        Saved::Duplicate(existing) => duplicate(&existing),
        Saved::Missing => laravel::abort!(404),
    }
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<i64>,
    Valid(input): Valid<SpaceForm>,
) -> laravel::Result<Redirect> {
    if spaces::find(user.id, id).await?.is_none() {
        laravel::abort!(404);
    }
    let name = named(input.name.as_deref())?;

    match spaces::rename(user.id, id, &name).await? {
        Saved::Saved(_) => Ok(Redirect::back()),
        Saved::Duplicate(existing) => duplicate(&existing),
        Saved::Missing => laravel::abort!(404),
    }
}

pub async fn destroy(Authenticated(user): Authenticated<User>, Params(id): Params<i64>) -> laravel::Result<Redirect> {
    if !spaces::delete(user.id, id).await? {
        laravel::abort!(404);
    }

    Ok(Redirect::to("/spaces"))
}

async fn screen(user: &User, selected: Option<i64>) -> laravel::Result<Page> {
    let now = laravel::now().timestamp();
    let (listed, grants, capabilities, connections) = tokio::try_join!(
        spaces::listed(user.id),
        grants::space_grants(user.id, None),
        spaces::capabilities(),
        connections::connections(user.id, now)
    )?;
    let changes = Changes::of(user.id);

    Ok(inertia::render(
        "Spaces",
        props! {
            account => user.id,
            spaces => inertia::live(listed, changes.spaces()?),
            grants => inertia::live(grants, changes.spaces()?).live(changes.connections()?),
            capabilities => capabilities,
            connections => inertia::live(connections, changes.connections()?),
            selectedSpaceId => selected,
            checkedAt => inertia::live(now, changes.spaces()?).live(changes.connections()?),
        },
    )
    .with_header("cache-control", "private, no-store"))
}

fn named(raw: Option<&str>) -> laravel::Result<SpaceName> {
    match SpaceName::parse(raw.unwrap_or_default()) {
        Ok(name) => Ok(name),
        Err(problem) => {
            invalid!(name => problem.explanation("Space"));
        }
    }
}

fn duplicate<T>(existing: &str) -> laravel::Result<T> {
    invalid!(name => format!("You already have a Space named “{existing}”."));
}
