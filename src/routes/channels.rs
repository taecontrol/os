use laravel::broadcast::Channels;
use laravel::prelude::*;

use crate::models::User;

pub fn routes(channel: &mut Channels) {
    channel.private("users.{user_id}", user);
}

async fn user(Params(user_id): Params<i64>, Authenticated(user): Authenticated<User>) -> bool {
    user.id == user_id
}
