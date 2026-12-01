use laravel::inertia::{self, Page, props};

pub async fn show() -> Page {
    inertia::render("Home", props! { appName => laravel::config().app.name.clone() })
}
