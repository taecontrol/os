use laravel::console::{Console, command};
use laravel::model::create;
use laravel::validation::{Validate, ValidationError};

use crate::http::handlers::passwords;
use crate::models::User;

const UNUSABLE_PASSWORD_LENGTH: usize = 64;

#[command(
    "user:create",
    about = "Create a user and print a link that lets them choose a password"
)]
pub async fn create_user(email: String, name: String, console: &mut Console) -> laravel::Result<u8> {
    let Some(email) = address(&email, console).await? else {
        return Ok(1);
    };

    if find(&email).await?.is_some() {
        console.error(format!(
            "A user with `{email}` already exists. Run `user:password-link {email}` for a new link."
        ));
        return Ok(1);
    }

    let user = create!(User {
        name: &name,
        email: &email,
        password: laravel::str::random(UNUSABLE_PASSWORD_LENGTH),
    })
    .await?;

    console.success(format!(
        "Created `{email}`. Hand them this link; it expires in 60 minutes:"
    ));
    console.line(passwords::link(&user)?);

    Ok(0)
}

#[command("user:password-link", about = "Print a new link that lets a user choose a password")]
pub async fn password_link(email: String, console: &mut Console) -> laravel::Result<u8> {
    let Some(email) = address(&email, console).await? else {
        return Ok(1);
    };

    let Some(user) = find(&email).await? else {
        console.error(format!("No user has `{email}`."));
        return Ok(1);
    };

    console.success(format!("Hand `{email}` this link; it expires in 60 minutes:"));
    console.line(passwords::link(&user)?);

    Ok(0)
}

#[command("user:delete", about = "Delete a user and everything they own")]
pub async fn delete_user(
    email: String,
    #[arg(long, help = "Delete without asking for confirmation")] force: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let Some(email) = address(&email, console).await? else {
        return Ok(1);
    };

    let Some(user) = find(&email).await? else {
        console.error(format!("No user has `{email}`."));
        return Ok(1);
    };

    if !force
        && !console
            .confirm(format!("Delete `{email}` and everything they own?"))
            .default(false)
            .await?
    {
        console.error("Nothing was deleted.");
        return Ok(1);
    }

    user.delete().await?;
    console.success(format!("Deleted `{email}`."));

    Ok(0)
}

#[derive(Validate)]
struct Address {
    #[validate(required, email)]
    email: String,
}

async fn address(typed: &str, console: &mut Console) -> laravel::Result<Option<String>> {
    let address = Address {
        email: typed.trim().to_lowercase(),
    };

    match address.validate().await {
        Ok(()) => Ok(Some(address.email)),
        Err(ValidationError::Invalid(errors)) => {
            for message in errors.errors().values().flatten() {
                console.error(message);
            }
            Ok(None)
        }
        Err(ValidationError::Failed(error)) => Err(error),
    }
}

async fn find(email: &str) -> laravel::Result<Option<User>> {
    User::query()
        .use_write_connection()
        .filter(User::email.eq(email))
        .first()
        .await
}
