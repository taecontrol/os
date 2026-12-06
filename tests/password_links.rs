mod support;

use std::time::Duration;

use app::models::User;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::validation::PasswordRule;
use support::{NEW_PASSWORD, PASSWORD, account, choose, printed_link, sign_in};

async fn ana_with_link(app: &Application) -> laravel::Result<String> {
    create!(User {
        name: "Ana",
        email: "ana@example.com",
        password: PASSWORD
    })
    .await?;
    Ok(printed_link(app, &["user:password-link", "ana@example.com"]).await)
}

async fn assert_unchanged(app: &Application, link: &str) {
    sign_in(app, "ana@example.com", PASSWORD).await.assert_authenticated();
    app.get(link).await.assert_inertia().component("auth/ChoosePassword");
}

async fn assert_dead(app: &Application, link: &str) {
    app.get(link).await.assert_inertia().component("auth/DeadLink");
    choose(app.post(link), NEW_PASSWORD)
        .await
        .assert_guest()
        .assert_inertia()
        .component("auth/DeadLink");
}

#[laravel::test]
async fn the_chosen_password_follows_the_registered_rule(app: Application) -> laravel::Result<()> {
    let link = ana_with_link(&app).await?;
    let eleven = "é".repeat(11);
    let seventy = "x".repeat(70);
    let cases: [(&str, &str, &str, &str); 5] = [
        ("", "", "password", "Enter a password."),
        (
            NEW_PASSWORD,
            "",
            "password_confirmation",
            "The two passwords do not match.",
        ),
        (
            NEW_PASSWORD,
            PASSWORD,
            "password_confirmation",
            "The two passwords do not match.",
        ),
        (&eleven, &eleven, "password", "This password has only 11 characters."),
        (
            &seventy,
            &seventy,
            "password",
            "This password has 70 characters. The limit is 64.",
        ),
    ];

    for (password, confirmation, field, message) in cases {
        let other = if field == "password" {
            "password_confirmation"
        } else {
            "password"
        };
        app.post(&link)
            .form([("password", password), ("password_confirmation", confirmation)])
            .await
            .assert_guest()
            .assert_invalid_messages(&[(field, message)])
            .assert_valid(&[other])
            .assert_session_missing_input("password")
            .assert_session_missing_input("password_confirmation");
        assert_unchanged(&app, &link).await;
    }

    app.swap(PasswordRule::min(25).max(64));
    let twenty = "y".repeat(20);
    choose(app.post(&link), &twenty)
        .await
        .assert_guest()
        .assert_invalid_messages(&[("password", "This password has only 20 characters.")]);
    assert_unchanged(&app, &link).await;
    choose(app.post(&link), &"z".repeat(25))
        .await
        .assert_authenticated()
        .assert_redirect_to("/");

    Ok(())
}

fn tampered(link: &str, part: &str) -> String {
    let (path, query) = link.split_once('?').expect("the link has a query");
    let mut path: Vec<String> = path.split('/').map(str::to_owned).collect();
    let mut query: Vec<String> = query.split('&').map(str::to_owned).collect();
    let segments = path.len();
    let target = match part {
        "user" => &mut path[segments - 2],
        "hash" => &mut path[segments - 1],
        "expires" => &mut query[0],
        _ => &mut query[1],
    };
    let last = target.pop().expect("the part is not empty");
    target.push(if last == '1' { '2' } else { '1' });
    format!("{}?{}", path.join("/"), query.join("&"))
}

#[laravel::test]
async fn a_link_works_for_its_holder_until_it_expires(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let link = ana_with_link(&app).await?;

    for part in ["user", "hash", "expires", "signature"] {
        assert_dead(&app, &tampered(&link, part)).await;
    }

    app.travel(59.minutes());
    assert_unchanged(&app, &link).await;

    app.travel(2.minutes());
    assert_dead(&app, &link).await;
    sign_in(&app, "ana@example.com", PASSWORD).await.assert_authenticated();

    let fresh = printed_link(&app, &["user:password-link", "ana@example.com"]).await;
    choose(app.post(&fresh), NEW_PASSWORD).await.assert_authenticated();

    Ok(())
}

#[laravel::test]
async fn using_one_link_retires_every_link(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let first = ana_with_link(&app).await?;
    app.travel(1.second());
    let second = printed_link(&app, &["user:password-link", "ana@example.com"]).await;
    assert_ne!(first, second);

    let used = choose(app.post(&first), NEW_PASSWORD).await;
    used.assert_authenticated().assert_redirect_to("/");
    assert_dead(&app, &first).await;
    assert_dead(&app, &second).await;

    choose(app.post(&first).with_cookies_from(&used), NEW_PASSWORD)
        .await
        .assert_redirect_to("/");
    choose(app.post(&first), NEW_PASSWORD)
        .await
        .assert_inertia()
        .component("auth/DeadLink");
    sign_in(&app, "ana@example.com", NEW_PASSWORD)
        .await
        .assert_authenticated();

    Ok(())
}

#[laravel::test]
async fn a_signed_in_visitor_keeps_their_own_account(app: Application) -> laravel::Result<()> {
    let link = ana_with_link(&app).await?;
    create!(User {
        name: "Bea",
        email: "bea@example.com",
        password: PASSWORD
    })
    .await?;
    let bea = sign_in(&app, "bea@example.com", PASSWORD).await;
    let dead = format!("{link}0");

    for target in [&link, &dead] {
        app.get(target).with_cookies_from(&bea).await.assert_redirect_to("/");
        choose(app.post(target).with_cookies_from(&bea), NEW_PASSWORD)
            .await
            .assert_redirect_to("/");
    }

    let home = account(app.get("/").with_cookies_from(&bea)).await;
    assert_eq!(home.as_deref(), Some("bea@example.com"));
    assert_unchanged(&app, &link).await;

    Ok(())
}

fn race_app() -> Application {
    support::race_app("passwords")
}

#[laravel::test(app = race_app)]
async fn two_submissions_of_one_link_let_only_the_first_write_choose_the_password(
    app: Application,
) -> laravel::Result<()> {
    const RIVAL_PASSWORD: &str = "quartz harbor beneath the dunes";
    app.command("migrate:fresh --force").await.assert_successful();
    let link = ana_with_link(&app).await?;
    let ana = User::query()
        .filter(User::email.eq("ana@example.com"))
        .first()
        .await?
        .expect("Ana exists");
    let id = ana.id;

    let mut holding = db::begin().await?;
    db::query!(holding, "UPDATE users SET name = name WHERE id = {id}")
        .update()
        .await?;

    let submit = |password: &'static str| {
        let (app, link) = (app.clone(), link.clone());
        laravel::task::spawn(async move { choose(app.post(&link), password).await })
    };
    let first = submit(NEW_PASSWORD);
    let second = submit(RIVAL_PASSWORD);
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(
        !first.is_finished() && !second.is_finished(),
        "both submissions passed the link check and wait to write"
    );

    holding.commit().await?;
    let outcomes = [
        (NEW_PASSWORD, first.await.expect("the first submission finished")),
        (RIVAL_PASSWORD, second.await.expect("the second submission finished")),
    ];
    let (chosen, lost): (Vec<_>, Vec<_>) = outcomes
        .into_iter()
        .partition(|(_, response)| response.status().is_redirection());
    assert_eq!((chosen.len(), lost.len()), (1, 1));
    let (winner, signed_in) = &chosen[0];
    let (loser, refused) = &lost[0];

    signed_in.assert_authenticated().assert_redirect_to("/");
    refused.assert_guest().assert_inertia().component("auth/DeadLink");
    sign_in(&app, "ana@example.com", winner).await.assert_authenticated();
    sign_in(&app, "ana@example.com", loser).await.assert_guest();
    assert_dead(&app, &link).await;

    Ok(())
}
