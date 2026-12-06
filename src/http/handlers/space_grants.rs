use laravel::auth::Authenticated;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::capabilities;
use crate::grants::{self, Change, GrantScope};
use crate::models::{GrantMode, User};
use crate::spaces::SpaceId;

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateSpaceGrant {
    #[validate(required)]
    mode: String,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params((connection_id, space_id, capability_key)): Params<(i64, i64, String)>,
    Valid(input): Valid<UpdateSpaceGrant>,
) -> laravel::Result<Redirect> {
    let catalog = capabilities::catalog().await?;
    let Some(capability) = catalog.find(&capability_key).map(|capability| capability.key()) else {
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

    let scope = GrantScope::Space(SpaceId::new(space_id));
    respond(grants::set(user.id, connection_id, capability, scope, mode).await?)
}

pub async fn destroy(
    Authenticated(user): Authenticated<User>,
    Params((connection_id, space_id, capability_key)): Params<(i64, i64, String)>,
) -> laravel::Result<Redirect> {
    let catalog = capabilities::catalog().await?;
    let Some(capability) = catalog.find(&capability_key).map(|capability| capability.key()) else {
        laravel::abort!(404);
    };

    let scope = GrantScope::Space(SpaceId::new(space_id));
    respond(grants::remove(user.id, connection_id, capability, scope).await?)
}

pub fn respond(change: Change) -> laravel::Result<Redirect> {
    match change {
        Change::Applied => Ok(Redirect::back()),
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
