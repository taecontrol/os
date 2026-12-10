use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::{ValidRequest, invalid};

use crate::agents::{self, Saved};
use crate::events::Changes;
use crate::models::User;
use crate::names::Name;

#[laravel::input]
#[validate(authenticated)]
pub struct AgentForm {
    name: Option<String>,
}

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let changes = Changes::of(user.id);

    Ok(inertia::render(
        "Agents",
        props! {
            account => user.id,
            agents => inertia::live(agents::listed(user.id).await?, changes.agents()?),
            limit => agents::max_per_user(),
        },
    )
    .with_header("cache-control", "private, no-store"))
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    input: ValidRequest<AgentForm>,
) -> laravel::Result<Redirect> {
    let name = named(input.name.as_deref())?;

    match agents::create(user.id, &name, None).await? {
        Saved::Saved(_) => Ok(Redirect::back()),
        Saved::Duplicate(existing) => duplicate(&existing),
        Saved::LimitReached(limit) => {
            invalid!(name => format!("You already have {limit} agents, the most OS keeps. Delete one to add another."));
        }
        Saved::Missing => laravel::abort!(404),
    }
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<i64>,
    Valid(input): Valid<AgentForm>,
) -> laravel::Result<Redirect> {
    let name = named(input.name.as_deref())?;

    match agents::rename(user.id, id, &name).await? {
        Saved::Saved(_) => Ok(Redirect::back()),
        Saved::Duplicate(existing) => duplicate(&existing),
        Saved::Missing | Saved::LimitReached(_) => laravel::abort!(404),
    }
}

pub async fn destroy(Authenticated(user): Authenticated<User>, Params(id): Params<i64>) -> laravel::Result<Redirect> {
    if !agents::delete(user.id, id).await? {
        laravel::abort!(404);
    }

    Ok(Redirect::to("/agents"))
}

fn named(raw: Option<&str>) -> laravel::Result<Name> {
    match Name::parse(raw.unwrap_or_default()) {
        Ok(name) => Ok(name),
        Err(problem) => {
            invalid!(name => problem.explanation("agent"));
        }
    }
}

fn duplicate<T>(existing: &str) -> laravel::Result<T> {
    invalid!(name => format!("You already have an agent named “{existing}”."));
}
