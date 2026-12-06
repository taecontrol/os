use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::agents;
use crate::grants;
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
    Valid(input): Valid<SpaceForm>,
) -> laravel::Result<Redirect> {
    let name = named(input)?;

    match spaces::create(user.id, &name).await? {
        Saved::Saved(space) => Ok(Redirect::to(format!("/spaces/{}", space.id))),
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
    let name = named(input)?;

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

    Ok(inertia::render(
        "Spaces",
        props! {
            account => user.id,
            spaces => spaces::listed(user.id).await?,
            grants => grants::space_grants(user.id, None).await?,
            capabilities => spaces::capabilities().await?,
            connections => agents::connections(user.id, now).await?,
            selectedSpaceId => selected,
            checkedAt => now,
        },
    )
    .with_header("cache-control", "private, no-store"))
}

fn named(input: SpaceForm) -> laravel::Result<SpaceName> {
    match SpaceName::parse(input.name.as_deref().unwrap_or_default()) {
        Ok(name) => Ok(name),
        Err(problem) => {
            invalid!(name => problem.explanation());
        }
    }
}

fn duplicate(existing: &str) -> laravel::Result<Redirect> {
    invalid!(name => format!("You already have a Space named “{existing}”."));
}
