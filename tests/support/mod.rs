#![allow(dead_code)]

use laravel::testing::prelude::*;
use laravel::testing::{TestRequest, TestResponse};

pub const PASSWORD: &str = "violet kayak under the pier";
pub const NEW_PASSWORD: &str = "seven lanterns drift north";

pub async fn printed_link(app: &Application, arguments: &[&str]) -> String {
    let command = app.command_args(arguments).await;
    command.assert_successful();
    command.output().trim().to_owned()
}

pub async fn sign_in(app: &Application, email: &str, password: &str) -> TestResponse {
    app.post("/login")
        .form([("email", email), ("password", password)])
        .await
}

pub async fn choose(request: TestRequest, password: &str) -> TestResponse {
    request
        .form([("password", password), ("password_confirmation", password)])
        .await
}

pub fn session_cookie(response: &TestResponse) -> (String, String) {
    let name = laravel::config().session.cookie.clone();
    let value = response.cookie(&name).expect("the response sets the session cookie");
    (name, value)
}

pub fn remember_cookie(response: &TestResponse) -> (String, String) {
    let value = response
        .cookie("remember_web")
        .expect("the response sets the remember cookie");
    ("remember_web".to_owned(), value)
}

pub async fn account(request: TestRequest) -> Option<String> {
    let response = request.await;
    if response.status().is_redirection() {
        response.assert_redirect_to("/login");
        return None;
    }
    let page = response.assert_inertia();
    page.component("Home");
    page.prop("email").and_then(|email| email.as_str()).map(str::to_owned)
}
