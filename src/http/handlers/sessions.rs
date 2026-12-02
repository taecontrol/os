use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia::{self, Inertia, Page, props};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit, TooManyAttempts};
use laravel::validation::{ValidRequest, invalid};

use crate::http::handlers::home;
use crate::models::User;

const FAILED_LOGINS: Limit = Limit::per_minute(5);

#[laravel::input]
#[validate(anyone)]
pub struct Login {
    #[transform(lowercase)]
    #[validate(required, email)]
    email: String,
    #[validate(required)]
    password: Password,
}

#[laravel::auth::page(login)]
pub async fn create() -> Page {
    inertia::render("auth/Login", props! {})
}

pub async fn store(auth: Auth<User>, login: ValidRequest<Login>) -> laravel::Result<Redirect> {
    let key = format!("login:{}|{}", login.email, login.request().ip());

    if let Err(throttled) = rate_limit::check(&key, FAILED_LOGINS).await? {
        return refuse(&throttled);
    }

    let Some(user) = auth.validate(&login.email, &login.password).await? else {
        rate_limit::hit(&key, FAILED_LOGINS).await?;
        invalid!(credentials => "The email or password is incorrect.");
    };

    rate_limit::clear(&key).await?;
    auth.login(&user).remember(true).await?;

    Ok(Redirect::intended(home::show, ()))
}

pub async fn destroy(auth: Auth<User>, inertia: Inertia) -> laravel::Result<Redirect> {
    auth.logout().await?;
    inertia.clear_history();

    Ok(Redirect::to(route!(create)?))
}

fn refuse(throttled: &TooManyAttempts) -> laravel::Result<Redirect> {
    let seconds = throttled.retry_after().as_millis().div_ceil(1_000).max(1);
    let unit = if seconds == 1 { "second" } else { "seconds" };

    inertia::flash("retryAfter", seconds)?;
    invalid!(throttle => format!("Too many attempts. Try again in {seconds} {unit}."));
}
