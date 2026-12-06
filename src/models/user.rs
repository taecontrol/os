use laravel::auth::{Authenticatable, RememberToken, UserProvider};
use laravel::db::{self, values};
use laravel::hash::PasswordHash;
use laravel::model::{Faker, IntoCreate, create, factory, model, update};
use laravel::time::Timestamp;

#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub email_verified_at: Option<Timestamp>,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Clone, Default)]
pub struct PrimaryUsers;

impl UserProvider for PrimaryUsers {
    type User = User;

    async fn find(&self, id: &i64) -> laravel::Result<Option<User>> {
        User::query()
            .use_write_connection()
            .filter(User::id.eq(*id))
            .first()
            .await
    }

    async fn find_for_login(&self, login: &str) -> laravel::Result<Option<User>> {
        User::query()
            .use_write_connection()
            .filter(User::email.eq(login.to_owned()))
            .first()
            .await
    }

    async fn update_password(&self, user: &User, password: &PasswordHash) -> laravel::Result<()> {
        update!(User::query().filter(User::id.eq(user.id)) {
            password: password.clone(),
        })
        .await?;
        Ok(())
    }

    async fn update_remember_token(&self, user: &User, token: &str) -> laravel::Result<()> {
        db::table("users")
            .filter(db::col("id").eq(user.id))
            .update(values! { remember_token: token })
            .await?;
        Ok(())
    }
}

#[factory(User)]
pub struct UserFactory;

impl UserFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<User> {
        create!(User {
            name: fake.name(),
            email: fake.unique().email(),
            email_verified_at: laravel::now(),
            password: "password",
        })
    }

    pub fn unverified(self) -> Self {
        self.state(|user, _| user.email_verified_at(None::<Timestamp>))
    }
}
