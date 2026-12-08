use laravel::auth::Authenticated;
use laravel::prelude::*;

use crate::inbox::{self, Marked};
use crate::models::User;

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Params(entry_id): Params<i64>,
) -> laravel::Result<StatusCode> {
    match inbox::mark_read(user.id, entry_id).await? {
        Marked::Read => Ok(StatusCode::NO_CONTENT),
        Marked::Missing => laravel::abort!(404),
    }
}
