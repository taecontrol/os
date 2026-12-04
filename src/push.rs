use base64::Engine;
use base64::alphabet::URL_SAFE;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, URL_SAFE_NO_PAD};
use laravel::config::Section;
use laravel::container::singleton;
use laravel::db::{self, values};
use laravel::model::update;
use ring::agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use url::{Host, Url};

use crate::config::push::Push;
use crate::models::{PushSubscription, User};

pub const KEY_SETTING: &str = "VAPID_PRIVATE_KEY";
const MAX_ENDPOINT_LENGTH: usize = 1024;
const APPLE_PUSH_DOMAIN: &str = "push.apple.com";
const AUTH_SECRET_BYTES: usize = 16;
const BROWSER_KEY_ENCODING: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

pub struct Subscription<'a> {
    pub endpoint: &'a str,
    pub p256dh: &'a str,
    pub auth: &'a str,
}

pub fn new_private_key() -> laravel::Result<String> {
    let document = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
        .map_err(|_| laravel::Error::msg("The system could not generate a P-256 key."))?;

    Ok(URL_SAFE_NO_PAD.encode(document.as_ref()))
}

pub struct PushKey {
    public: Option<String>,
}

impl PushKey {
    pub fn public(&self) -> Option<&str> {
        self.public.as_deref()
    }
}

#[singleton]
async fn push_key(push: Section<Push>) -> laravel::Result<PushKey> {
    Ok(PushKey {
        public: public_key(push.private_key.as_deref()),
    })
}

fn public_key(configured: Option<&str>) -> Option<String> {
    let Some(encoded) = configured.map(str::trim).filter(|encoded| !encoded.is_empty()) else {
        tracing::warn!("Notifications are not set up: {KEY_SETTING} is not set.");
        return None;
    };

    let Some(pair) = key_pair(encoded) else {
        tracing::warn!("Notifications are not set up: {KEY_SETTING} is not a P-256 key from `push:key`.");
        return None;
    };
    Some(URL_SAFE_NO_PAD.encode(pair.public_key()))
}

pub fn is_apple_endpoint(endpoint: &str) -> bool {
    if endpoint.len() > MAX_ENDPOINT_LENGTH {
        return false;
    }
    let Ok(url) = Url::parse(endpoint) else {
        return false;
    };
    let is_apple_host = matches!(
        url.host(),
        Some(Host::Domain(host)) if host == APPLE_PUSH_DOMAIN || host.ends_with(".push.apple.com")
    );

    url.scheme() == "https"
        && is_apple_host
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.as_str() == endpoint
}

pub fn is_public_key(encoded: &str) -> bool {
    decoded(encoded).is_some_and(|bytes| is_uncompressed_p256_point(&bytes))
}

fn is_uncompressed_p256_point(bytes: &[u8]) -> bool {
    let Ok(ephemeral) = EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new()) else {
        return false;
    };
    agree_ephemeral(ephemeral, &UnparsedPublicKey::new(&ECDH_P256, bytes), |_| ()).is_ok()
}

pub fn is_auth_secret(encoded: &str) -> bool {
    decoded(encoded).is_some_and(|bytes| bytes.len() == AUTH_SECRET_BYTES)
}

pub async fn subscribe(user: &User, subscription: Subscription<'_>) -> laravel::Result<bool> {
    db::transaction(async |_| {
        let password_unchanged = User::query()
            .filter(User::id.eq(user.id) & User::password.eq(&user.password))
            .shared_lock()
            .value(User::id)
            .await?
            .is_some();
        if !password_unchanged {
            return Ok(false);
        }

        let now = laravel::now().timestamp();
        let inserted = db::table("push_subscriptions")
            .insert_or_ignore(values! {
                user_id: user.id,
                endpoint: subscription.endpoint,
                p256dh: subscription.p256dh,
                auth: subscription.auth,
                created_at: now,
                updated_at: now,
            })
            .await?;
        if inserted > 0 {
            return Ok(true);
        }
        let owned = update!(owned(user.id, subscription.endpoint) {
            p256dh: subscription.p256dh,
            auth: subscription.auth,
        })
        .await?;

        Ok(owned > 0)
    })
    .await
}

pub async fn holds(owner_id: i64, endpoint: &str) -> laravel::Result<bool> {
    owned(owner_id, endpoint).exists().await
}

pub async fn remove(owner_id: i64, endpoint: &str) -> laravel::Result<()> {
    owned(owner_id, endpoint).delete().await?;

    Ok(())
}

pub async fn forget_every_device(owner_id: i64) -> laravel::Result<()> {
    PushSubscription::query()
        .filter(PushSubscription::user_id.eq(owner_id))
        .delete()
        .await?;

    Ok(())
}

fn owned(owner_id: i64, endpoint: &str) -> db::Builder<PushSubscription> {
    PushSubscription::query().filter(PushSubscription::user_id.eq(owner_id) & PushSubscription::endpoint.eq(endpoint))
}

fn key_pair(encoded: &str) -> Option<EcdsaKeyPair> {
    let document = URL_SAFE_NO_PAD.decode(encoded).ok()?;
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &document, &SystemRandom::new()).ok()
}

fn decoded(encoded: &str) -> Option<Vec<u8>> {
    BROWSER_KEY_ENCODING.decode(encoded).ok()
}
