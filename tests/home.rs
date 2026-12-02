use laravel::testing::prelude::*;

#[laravel::test]
async fn guests_are_sent_to_sign_in(app: Application) {
    app.get("/").await.assert_redirect_to("/login");
}

#[laravel::test]
async fn the_health_endpoint_responds(app: Application) {
    app.get("/up").await.assert_ok();
}
