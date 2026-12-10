use laravel::auth::{Authenticate, RedirectIfAuthenticated};
use laravel::prelude::*;

use crate::http::handlers::{
    agents, authorizations, connection_revocations, connection_spaces, connections, entry_reads, grants, guide, home,
    inbox, inbox_reads, passwords, push_subscription_checks, push_subscriptions, sessions, space_grants, spaces,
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
        route.get("/connections/{connection}", connections::show);
        route.post("/connections/{connection}/revocation", connection_revocations::store);
        route.put("/connections/{connection}/grants/{capability}", grants::update);
        route.delete("/connections/{connection}/grants/{capability}", grants::destroy);
        route.get("/connections/{connection}/spaces", connection_spaces::index);
        route.delete("/connections/{connection}/spaces/{space}", connection_spaces::destroy);
        route.put(
            "/connections/{connection}/spaces/{space}/grants/{capability}",
            space_grants::update,
        );
        route.delete(
            "/connections/{connection}/spaces/{space}/grants/{capability}",
            space_grants::destroy,
        );
        route.get("/spaces", spaces::index);
        route.post("/spaces", spaces::store);
        route.get("/spaces/{space}", spaces::show);
        route.put("/spaces/{space}", spaces::update);
        route.delete("/spaces/{space}", spaces::destroy);
        route.get("/agents", agents::index);
        route.post("/agents", agents::store);
        route.put("/agents/{agent}", agents::update);
        route.delete("/agents/{agent}", agents::destroy);
        route.get("/inbox", inbox::index);
        route.get("/inbox/{entry}", inbox::show);
        route.post("/inbox/read", inbox_reads::store);
        route.post("/inbox/{entry}/read", entry_reads::store);
        route.get("/connect", guide::show);
        route.post("/push-subscriptions", push_subscriptions::store);
        route.delete("/push-subscriptions", push_subscriptions::destroy);
        route.post("/push-subscriptions/check", push_subscription_checks::store);
    });

    route.fallback(async || laravel::abort(404));
}
