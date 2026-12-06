use laravel::auth::Auth;
use laravel::db;
use laravel::hash::{Password, PasswordHash};
use laravel::inertia::{self, Page, props};
use laravel::model::update;
use laravel::prelude::*;
use laravel::url;
use laravel::validation::{Field, InputValue, Rule, RuleError, ValidationRule};
use sha2::{Digest, Sha256};

use crate::http::handlers::home;
use crate::models::User;
use crate::push;

pub const MIN_LENGTH: usize = 15;
pub const MAX_LENGTH: usize = 64;

#[laravel::input]
#[validate(anyone)]
pub struct ChosenPassword {
    #[validate(required.message("Enter a password."), RegisteredPolicyCounted)]
    password: Password,
    #[validate(SameAsPassword)]
    password_confirmation: Option<Password>,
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
    let Some(linked) = linked_user(&request).await? else {
        return Ok(dead_link().into_response());
    };
    let chosen: ChosenPassword = request.validate().await?;

    let chosen_by = db::transaction(async |_| {
        let link_unused = User::query().filter(User::id.eq(linked.id) & User::password.eq(&linked.password));
        let written = update!(link_unused {
            password: &chosen.password
        })
        .await?;
        if written == 0 {
            return Ok(None);
        }
        push::forget_every_device(linked.id).await?;
        User::find(linked.id).await
    })
    .await?;
    let Some(user) = chosen_by else {
        return Ok(dead_link().into_response());
    };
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
    let Some(user) = User::query()
        .use_write_connection()
        .filter(User::id.eq(id))
        .first()
        .await?
    else {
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

struct RegisteredPolicyCounted;

impl ValidationRule for RegisteredPolicyCounted {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match Rule::password().validate(field).await {
            Err(RuleError::Invalid(_)) => {}
            outcome => return outcome,
        }

        let length = text(field.value).chars().count();
        if length > MAX_LENGTH {
            return Err(field.reject(format!(
                "This password has {length} characters. The limit is {MAX_LENGTH}."
            )));
        }
        let unit = if length == 1 { "character" } else { "characters" };
        Err(field.reject(format!("This password has only {length} {unit}.")))
    }
}

struct SameAsPassword;

impl ValidationRule for SameAsPassword {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        if text(field.value) == text(field.get("password")) {
            return Ok(());
        }
        Err(field.reject("The two passwords do not match."))
    }

    fn implicit(&self) -> bool {
        true
    }
}

fn text(value: Option<&InputValue>) -> &str {
    value.and_then(InputValue::as_str).unwrap_or_default()
}
