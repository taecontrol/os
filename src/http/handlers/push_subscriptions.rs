use laravel::auth::Authenticated;
use laravel::prelude::*;
use laravel::validation::{Field, RuleError, ValidationRule, invalid};

use crate::models::User;
use crate::push::{self, Subscription};

#[laravel::input]
#[validate(authenticated)]
pub struct NewPushSubscription {
    #[validate(required, AppleEndpoint)]
    endpoint: String,
    #[validate(required, PublicKey)]
    p256dh: String,
    #[validate(required, AuthSecret)]
    auth: String,
}

#[laravel::input]
#[validate(authenticated)]
pub struct PushAddress {
    #[validate(required)]
    pub endpoint: String,
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(input): Valid<NewPushSubscription>,
) -> laravel::Result<StatusCode> {
    let subscription = Subscription {
        endpoint: &input.endpoint,
        p256dh: &input.p256dh,
        auth: &input.auth,
    };

    if !push::subscribe(&user, subscription).await? {
        invalid!(endpoint => "OS couldn't turn on notifications for this address.");
    }

    Ok(StatusCode::NO_CONTENT)
}

pub async fn destroy(
    Authenticated(user): Authenticated<User>,
    Valid(address): Valid<PushAddress>,
) -> laravel::Result<StatusCode> {
    push::remove(user.id, &address.endpoint).await?;

    Ok(StatusCode::NO_CONTENT)
}

struct AppleEndpoint;

impl ValidationRule for AppleEndpoint {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        if field
            .value
            .and_then(|value| value.as_str())
            .is_some_and(push::is_apple_endpoint)
        {
            return Ok(());
        }
        Err(field.reject("OS accepts only Apple push addresses."))
    }
}

struct PublicKey;

impl ValidationRule for PublicKey {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        if field
            .value
            .and_then(|value| value.as_str())
            .is_some_and(push::is_public_key)
        {
            return Ok(());
        }
        Err(field.reject("The p256dh key must be an uncompressed P-256 point."))
    }
}

struct AuthSecret;

impl ValidationRule for AuthSecret {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        if field
            .value
            .and_then(|value| value.as_str())
            .is_some_and(push::is_auth_secret)
        {
            return Ok(());
        }
        Err(field.reject("The auth secret must be 16 bytes."))
    }
}
