use laravel::auth::Authenticated;
use laravel::prelude::*;

use crate::connections;
use crate::models::User;

pub async fn store(Authenticated(user): Authenticated<User>, Params(id): Params<i64>) -> laravel::Result<Redirect> {
    if !connections::revoke(user.id, id).await? {
        laravel::abort!(404);
    }

    Ok(Redirect::back())
}
