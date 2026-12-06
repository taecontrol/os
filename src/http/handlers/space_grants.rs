use laravel::auth::Authenticated;
use laravel::prelude::*;
use laravel::validation::{ValidRequest, invalid};

use crate::capabilities::{self, Capability, Owner, Scope};
use crate::grants::{self, Change, GrantScope};
use crate::models::{GrantMode, User};
use crate::modules;
use crate::spaces::{self, SpaceId};

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateSpaceGrant {
    #[validate(required)]
    mode: String,
}

pub fn wants_json(request: &Request) -> bool {
    request.header("x-inertia").is_none()
        && request.header("x-requested-with") == Some("XMLHttpRequest")
        && request
            .header("accept")
            .is_some_and(|value| value.contains("application/json"))
}

async fn ensure_capability_on(
    user_id: i64,
    connection_id: i64,
    space_id: i64,
    capability: Capability,
) -> laravel::Result<()> {
    if !matches!(capability.scope(), Scope::Space(_)) {
        laravel::abort!(404);
    }
    if let Owner::Module(module) = capability.owner()
        && !modules::is_on(module).await
    {
        if grants::space_permissions(user_id, connection_id).await?.is_none()
            || spaces::find(user_id, space_id).await?.is_none()
        {
            laravel::abort!(404);
        }
        return Err(laravel::abort_with(
            409,
            "Spaces are paused on this OS. Your Spaces and permissions are kept.",
        ));
    }
    Ok(())
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params((connection_id, space_id, capability_key)): Params<(i64, i64, String)>,
    input: ValidRequest<UpdateSpaceGrant>,
) -> laravel::Result<Response> {
    let json = wants_json(input.request());
    let catalog = capabilities::catalog().await?;
    let Some(capability) = catalog.find(&capability_key).copied() else {
        laravel::abort!(404);
    };
    let mode = match input.mode.as_str() {
        "allow" => GrantMode::Allow,
        "ask" => GrantMode::Ask,
        "deny" => GrantMode::Deny,
        _ => {
            if grants::space_permissions(user.id, connection_id).await?.is_none() {
                laravel::abort!(404);
            }
            invalid!(mode => "This permission can only be turned on or off.");
        }
    };
    ensure_capability_on(user.id, connection_id, space_id, capability).await?;

    let scope = GrantScope::Space(SpaceId::new(space_id));
    respond(
        grants::set(user.id, connection_id, capability.key(), scope, mode).await?,
        json,
    )
}

pub async fn destroy(
    Authenticated(user): Authenticated<User>,
    Params((connection_id, space_id, capability_key)): Params<(i64, i64, String)>,
    request: Request,
) -> laravel::Result<Response> {
    let json = wants_json(&request);
    let catalog = capabilities::catalog().await?;
    let Some(capability) = catalog.find(&capability_key).copied() else {
        laravel::abort!(404);
    };

    let scope = GrantScope::Space(SpaceId::new(space_id));
    respond(
        grants::remove(user.id, connection_id, capability.key(), scope).await?,
        json,
    )
}

pub fn respond(change: Change, json: bool) -> laravel::Result<Response> {
    match change {
        Change::Applied if json => Ok(StatusCode::NO_CONTENT.into_response()),
        Change::Applied => Ok(Redirect::back().into_response()),
        Change::CapabilityMissing | Change::ScopeMismatch | Change::ConnectionMissing | Change::SpaceMissing => {
            laravel::abort!(404)
        }
        Change::ConnectionEnded => {
            invalid!(mode => "This connection has ended and its access to Spaces can't change.");
        }
        Change::ModeNotSettable => {
            invalid!(mode => "This permission can only be turned on or off.");
        }
    }
}
