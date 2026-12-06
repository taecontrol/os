use laravel::config::database::{ConnectionConfig, Database};
use laravel::config::{self, Env};
use laravel::db::{self, Driver, col, values};
use laravel::time::ToSpan;

#[config::section]
fn database(env: &Env) -> Database {
    let mut database = Database::from_env(env);

    database
        .add_connection("postgres", ConnectionConfig::new("postgres://postgres@127.0.0.1/os"))
        .add_connection(
            "sqlite",
            ConnectionConfig::new("sqlite://storage/app/database.sqlite?mode=rwc"),
        )
        .apply_env(env);
    for connection in database.connections.values_mut() {
        connection.acquire_timeout = 5.seconds().into();
    }

    database
}

pub(crate) async fn reserve_sqlite_writer() -> laravel::Result<()> {
    if db::default_connection()?.driver() == Driver::Sqlite {
        db::table("grants")
            .filter(col("id").eq(-1_i64))
            .update(values! { id: -1_i64 })
            .await?;
    }

    Ok(())
}
