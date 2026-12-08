use laravel::auth::Authenticated;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::inbox;
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct ReadThrough {
    #[validate(required, min_value(1))]
    through: i64,
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(input): Valid<ReadThrough>,
) -> laravel::Result<StatusCode> {
    if inbox::mark_read_through(user.id, input.through).await?.is_none() {
        invalid!(through => "This position is newer than your Inbox.");
    }

    Ok(StatusCode::NO_CONTENT)
}
