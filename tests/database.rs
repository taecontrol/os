use std::time::Duration;

use laravel::config::database::Database;
use laravel::testing::prelude::*;

fn selecting_its_own_connection() -> Application {
    app::testing::configure().with_env("DB_CONNECTION", "selected").create()
}

#[laravel::test(app = selecting_its_own_connection)]
fn every_pool_stops_waiting_for_a_connection_after_about_five_seconds() {
    let config = laravel::config();
    let database = config.section::<Database>();
    assert!(database.connections.contains_key("selected"));
    for (name, connection) in &database.connections {
        let budget = *connection.acquire_timeout;
        let about_five = Duration::from_secs(4)..=Duration::from_secs(6);
        assert!(about_five.contains(&budget), "the {name} pool waits {budget:?}");
    }
}
