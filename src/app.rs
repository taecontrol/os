use laravel::foundation::ApplicationBuilder;
use laravel::http::middleware::{ConvertEmptyStringsToNull, TrimStrings};
use laravel::validation::PasswordRule;
use laravel::{Application, inertia};
use tower_http::compression::predicate::{DefaultPredicate, NotForContentType, Predicate};
use tower_http::compression::{CompressionLayer, CompressionLevel};

use crate::agents;
use crate::http::handlers::passwords;
use crate::http::middleware::{HandleInertiaRequests, cache_build_assets, guard_mcp_origin};
use crate::inbox;
use crate::models::PrimaryUsers;
use crate::modules::{self, Module, Modules};
use crate::routes;
use crate::storage_claims;
use crate::transfers;

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    configure_shipping(shipped())
}

pub fn shipped() -> Vec<Module> {
    vec![modules::notes::module()]
}

pub fn configure_shipping(modules: Vec<Module>) -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(storage_claims::Provider);
            providers.add(inbox::Provider);
            providers.add(agents::Provider);
            providers.add(Modules::new(modules));
        })
        .with_migrations(migrations())
        .with_schema(laravel::db::schema!("database/schema"))
        .with_services(|app| {
            app.instance(PrimaryUsers);
            app.instance(PasswordRule::min(passwords::MIN_LENGTH).max(passwords::MAX_LENGTH));
        })
        .with_auth(|auth, _| {
            auth.session::<PrimaryUsers>();
        })
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
                .routes(routes::machine::routes)
                .channels(routes::channels::routes)
                .health("/up");
        })
        .with_errors(|errors, _| {
            errors.dont_flash(["endpoint", "p256dh", "auth"]);
        })
        .with_middleware(|middleware, _| {
            middleware.replace(TrimStrings::except(["body"]));
            middleware.replace(ConvertEmptyStringsToNull::except(["body", "title"]));
            middleware.append(laravel::http::layer(
                CompressionLayer::new()
                    .quality(CompressionLevel::Precise(4))
                    .compress_when(
                        DefaultPredicate::new().and(NotForContentType::const_new("application/octet-stream")),
                    ),
            ));
            middleware.append(cache_build_assets);
            middleware.append(guard_mcp_origin);
            middleware.append(transfers::audit_rejected_payloads);
            middleware.web(|web| {
                web.append(inertia::middleware(HandleInertiaRequests));
            });
        })
}

pub fn create() -> Application {
    configure().create()
}
