mod support;

use laravel::testing::prelude::*;
use support::{PASSWORD, sign_in, user};

const KNOWN_PRIVATE_KEY: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQghpWkbamRXW47neZss-fOPzDh9nGyi1YlbLrkTyOHyR6hRANCAASbyxbQqUsNJxFKItNi63Is2SbJC9pls8_hHwkmohfFIq6hm1eid2lUxRo5mD2lwvcGQ66IMiGErk5OPR5PwWMd";
const KNOWN_PUBLIC_KEY: &str =
    "BJvLFtCpSw0nEUoi02LrcizZJskL2mWzz-EfCSaiF8UirqGbV6J3aVTFGjmYPaXC9wZDrogyIYSuTk49Hk_BYx0";

fn with_known_push_key() -> Application {
    app::testing::configure()
        .with_env("VAPID_PRIVATE_KEY", KNOWN_PRIVATE_KEY)
        .create()
}

#[cfg(unix)]
#[laravel::test]
async fn push_key_writes_a_file_only_its_owner_reads_and_never_shows_the_key(app: Application) -> laravel::Result<()> {
    use std::fs::{self, DirBuilder};
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    let folder = std::env::temp_dir().join(format!("os-push-key-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    DirBuilder::new().mode(0o700).create(&folder)?;
    let file = folder.join("push.key");
    let path = file.to_string_lossy().into_owned();

    let written = app.command_args(["push:key", path.as_str()]).await;
    written.assert_successful();
    let key = fs::read_to_string(&file)?;
    assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o777, 0o600);

    let again = app.command_args(["push:key", path.as_str()]).await;
    again.assert_failed();
    assert!(
        fs::read_to_string(&file)? == key,
        "a second run leaves the first key in place"
    );
    for run in [&written, &again] {
        let shown = format!("{}{}", run.output(), run.error_output());
        assert!(
            !key.trim().is_empty() && !shown.contains(key.trim()),
            "the key stays out of the output"
        );
    }
    fs::remove_dir_all(&folder)?;

    Ok(())
}

#[laravel::test(app = with_known_push_key)]
async fn home_gives_the_phone_only_the_public_half_of_the_push_key(app: Application) -> laravel::Result<()> {
    user("ana@example.com").await?;
    let ana = sign_in(&app, "ana@example.com", PASSWORD).await;

    let home = app.get("/").with_cookies_from(&ana).await;
    home.assert_inertia()
        .component("Home")
        .equals("pushKey", KNOWN_PUBLIC_KEY);
    assert!(
        !home.text().contains(KNOWN_PRIVATE_KEY),
        "Home never carries the private key"
    );

    Ok(())
}
