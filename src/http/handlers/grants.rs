use laravel::auth::Authenticated;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::capabilities;
use crate::connections;
use crate::grants::{self, Change, GrantScope};
use crate::models::{GrantMode, User};

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateGrant {
    #[validate(required)]
    mode: String,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params((connection_id, capability_key)): Params<(i64, String)>,
    Valid(input): Valid<UpdateGrant>,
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
            if !connections::exists(user.id, connection_id).await? {
                laravel::abort!(404);
            }
            invalid!(mode => "This permission can only be allowed or turned off.");
        }
    };

    match grants::set(user.id, connection_id, capability, GrantScope::Installation, mode).await? {
        Change::Applied => Ok(Redirect::back()),
        Change::CapabilityMissing | Change::ScopeMismatch | Change::ConnectionMissing | Change::SpaceMissing => {
            laravel::abort!(404)
        }
        Change::ConnectionEnded => {
            invalid!(mode => "This connection has ended and can't be given permissions.");
        }
        Change::ModeNotSettable => {
            invalid!(mode => "This permission can only be allowed or turned off.");
        }
    }
}

pub async fn destroy(
    Authenticated(user): Authenticated<User>,
    Params((connection_id, capability_key)): Params<(i64, String)>,
) -> laravel::Result<Redirect> {
    let catalog = capabilities::catalog().await?;
    let Some(capability) = catalog.find(&capability_key).map(|capability| capability.key()) else {
        laravel::abort!(404);
    };

    match grants::remove(user.id, connection_id, capability, GrantScope::Installation).await? {
        Change::Applied => Ok(Redirect::back()),
        Change::CapabilityMissing | Change::ScopeMismatch | Change::ConnectionMissing | Change::SpaceMissing => {
            laravel::abort!(404)
        }
        Change::ConnectionEnded => {
            invalid!(mode => "This connection has ended and its permissions can't be changed.");
        }
        Change::ModeNotSettable => {
            invalid!(mode => "This permission can't be changed.");
        }
    }
}
