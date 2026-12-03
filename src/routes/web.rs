use laravel::auth::{Authenticate, RedirectIfAuthenticated};
use laravel::prelude::*;

use crate::http::handlers::{
    authorizations, connection_revocations, connections, guide, home, passwords, push_subscription_checks,
    push_subscriptions, sessions,
};

pub fn routes(route: &mut Router) {
    route.middleware(RedirectIfAuthenticated).group(|route| {
        route.get("/login", sessions::create);
        route.post("/login", sessions::store);
        route.get("/password/{user}/{hash}", passwords::edit);
        route.post("/password/{user}/{hash}", passwords::update);
    });

    route.middleware(Authenticate).group(|route| {
        route.get("/", home::show);
        route.post("/logout", sessions::destroy);
        route.get("/oauth/authorize", authorizations::create);
        route.post("/oauth/authorize", authorizations::store);
        route.get("/connections", connections::index);
        route.post("/connections/{connection}/revocation", connection_revocations::store);
        route.get("/connect", guide::show);
        route.post("/push-subscriptions", push_subscriptions::store);
        route.delete("/push-subscriptions", push_subscriptions::destroy);
        route.post("/push-subscriptions/check", push_subscription_checks::store);
    });

    route.fallback(async || laravel::abort(404));
}
