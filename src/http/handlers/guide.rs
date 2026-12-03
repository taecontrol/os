use laravel::inertia::{self, Page, props};

use crate::clients::Client;
use crate::oauth;

pub async fn show() -> Page {
    inertia::render(
        "Guide",
        props! {
            mcpUrl => oauth::resource(),
            clients => Client::catalog(),
        },
    )
}
