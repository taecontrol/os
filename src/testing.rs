use laravel::Application;
use laravel::foundation::ApplicationBuilder;

use crate::modules::Module;

pub fn create() -> Application {
    configure().create()
}

pub fn configure() -> ApplicationBuilder {
    configure_shipping(crate::shipped())
}

pub fn configure_shipping(modules: Vec<Module>) -> ApplicationBuilder {
    let mut builder = shipping(modules);

    if std::env::var_os("DATABASE_URL").is_none() {
        builder = builder.with_envs([
            ("DB_CONNECTION", "sqlite"),
            ("DATABASE_URL", "sqlite://storage/app/testing.sqlite?mode=rwc"),
        ]);
    }

    builder.refresh_database()
}

pub fn shipping(modules: Vec<Module>) -> ApplicationBuilder {
    crate::configure_shipping(modules)
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "testing"),
            ("APP_DEBUG", "true"),
            ("BCRYPT_ROUNDS", "4"),
            ("BROADCAST_CONNECTION", "discard"),
            ("CACHE_STORE", "memory"),
            ("FEATURE_STORE", "memory"),
            ("INERTIA_SSR", "false"),
            ("MAIL_MAILER", "log"),
            ("OTEL_SDK_DISABLED", "true"),
            ("QUEUE_CONNECTION", "sync"),
            ("SEARCH_ENGINE", "database"),
            ("SESSION_DRIVER", "memory"),
            ("SMS_SENDER", "log"),
            ("WORKFLOW_STORE", "memory"),
        ])
}
