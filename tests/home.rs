use laravel::testing::prelude::*;

#[laravel::test]
async fn the_home_page_renders(app: Application) {
    app.get("/")
        .await
        .assert_ok()
        .assert_inertia()
        .component("Home")
        .has("appName");
}

#[laravel::test]
async fn the_health_endpoint_responds(app: Application) {
    app.get("/up").await.assert_ok();
}
