use laravel::auth::Auth;
use laravel::hash::{Password, PasswordHash};
use laravel::inertia::{self, Page, props};
use laravel::model::update;
use laravel::prelude::*;
use laravel::url;
use laravel::validation::{Field, Message, RuleError, ValidationRule};
use sha2::{Digest, Sha256};

use crate::http::handlers::home;
use crate::models::User;

pub const MIN_LENGTH: usize = 15;
pub const MAX_LENGTH: usize = 64;

#[laravel::input]
#[validate(anyone)]
pub struct ChosenPassword {
    #[validate(required.message("Enter a password."), Length)]
    password: Password,
    #[validate(same(password).message("The two passwords do not match."))]
    password_confirmation: Password,
}

pub fn link(user: &User) -> laravel::Result<String> {
    url::temporary_signed_route(
        edit,
        60.minutes(),
        [("user", user.id.to_string()), ("hash", fingerprint(&user.password))],
    )
}

pub async fn edit(request: Request) -> laravel::Result<Page> {
    let Some(user) = linked_user(&request).await? else {
        return Ok(dead_link());
    };

    Ok(inertia::render(
        "auth/ChoosePassword",
        props! { email => user.email, minLength => MIN_LENGTH, maxLength => MAX_LENGTH },
    ))
}

pub async fn update(auth: Auth<User>, request: Request) -> laravel::Result<Response> {
    let Some(mut user) = linked_user(&request).await? else {
        return Ok(dead_link().into_response());
    };
    let chosen: ChosenPassword = request.validate().await?;

    update!(user {
        password: &chosen.password
    })
    .await?;
    auth.login(&user).remember(true).await?;

    Ok(redirect!(home::show).into_response())
}

async fn linked_user(request: &Request) -> laravel::Result<Option<User>> {
    if !request.has_valid_signature() {
        return Ok(None);
    }
    let Some(id) = request.route("user").and_then(|id| id.parse::<i64>().ok()) else {
        return Ok(None);
    };
    let Some(user) = User::find(id).await? else {
        return Ok(None);
    };

    let current = fingerprint(&user.password);
    Ok((request.route("hash") == Some(current.as_str())).then_some(user))
}

fn dead_link() -> Page {
    inertia::render("auth/DeadLink", props! {})
}

fn fingerprint(password: &PasswordHash) -> String {
    Sha256::digest(password.as_str())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

struct Length;

impl ValidationRule for Length {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let length = field
            .value
            .and_then(|value| value.as_str())
            .map_or(0, |value| value.chars().count());

        if length < MIN_LENGTH {
            let unit = if length == 1 { "character" } else { "characters" };
            return Err(field.reject(Message::new(format!("This password has only {length} {unit}."))));
        }
        if length > MAX_LENGTH {
            return Err(field.reject(Message::new(format!(
                "This password has {length} characters. The limit is {MAX_LENGTH}."
            ))));
        }

        Ok(())
    }
}
