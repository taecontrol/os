pub mod crypto;
pub mod transport;
pub mod vapid;

use std::time::Duration;

use base64::Engine;
use base64::alphabet::URL_SAFE;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, URL_SAFE_NO_PAD};
use laravel::config::Section;
use laravel::container::singleton;
use laravel::db::{self, col, values};
use laravel::stream::{self, StreamExt};
use ring::agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde::Serialize;
use url::{Host, Url};

use crate::config::push::Push;
use crate::models::{PushSubscription, User};
use crate::oauth;
use crate::push::transport::{Answer, Endpoint, Outgoing, PushTransport, Unreached};

pub const KEY_SETTING: &str = "VAPID_PRIVATE_KEY";
pub const DELIVERY_BUDGET: Duration = Duration::from_secs(20);
const MAX_ENDPOINT_LENGTH: usize = 1024;
const APPLE_PUSH_DOMAIN: &str = "push.apple.com";
const AUTH_SECRET_BYTES: usize = 16;
const MAX_CONCURRENT_PUSHES: usize = 8;
const DECLARATIVE_WEB_PUSH_MAGIC: u16 = 8030;
const BROWSER_KEY_ENCODING: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

pub struct Subscription<'a> {
    pub endpoint: &'a str,
    pub p256dh: &'a str,
    pub auth: &'a str,
}

pub struct Message<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub navigate: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Sent,
    NoRecipients,
    TimedOut,
    Unreachable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undeliverable {
    NotConfigured,
    Unavailable,
}

struct Signer {
    pair: EcdsaKeyPair,
    public: String,
}

pub struct PushKey {
    signer: Option<Signer>,
}

impl PushKey {
    pub fn public(&self) -> Option<&str> {
        self.signer.as_ref().map(|signer| signer.public.as_str())
    }
}

#[singleton]
async fn push_key(push: Section<Push>) -> laravel::Result<PushKey> {
    Ok(PushKey {
        signer: load_signer(push.private_key.as_deref()),
    })
}

fn load_signer(configured: Option<&str>) -> Option<Signer> {
    let Some(encoded) = configured.map(str::trim).filter(|encoded| !encoded.is_empty()) else {
        tracing::warn!("Notifications are not set up: {KEY_SETTING} is not set.");
        return None;
    };

    let Some(pair) = key_pair(encoded) else {
        tracing::warn!("Notifications are not set up: {KEY_SETTING} is not a P-256 key from `push:key`.");
        return None;
    };
    let public = URL_SAFE_NO_PAD.encode(pair.public_key());

    Some(Signer { pair, public })
}

pub fn new_private_key() -> laravel::Result<String> {
    let document = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
        .map_err(|_| laravel::Error::msg("The system could not generate a P-256 key."))?;

    Ok(URL_SAFE_NO_PAD.encode(document.as_ref()))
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
                revision: 1_i64,
                created_at: now,
                updated_at: now,
            })
            .await?;
        if inserted > 0 {
            return Ok(true);
        }
        let owned = db::table("push_subscriptions")
            .filter(col("user_id").eq(user.id) & col("endpoint").eq(subscription.endpoint))
            .update(values! {
                p256dh: subscription.p256dh,
                auth: subscription.auth,
                revision: col("revision") + 1_i64,
                updated_at: now,
            })
            .await?;

        Ok(owned > 0)
    })
    .await
}

pub async fn holds(owner_id: i64, endpoint: &str) -> laravel::Result<bool> {
    owned(owner_id, endpoint).use_write_connection().exists().await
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

#[derive(Serialize)]
struct DeclarativePayload<'a> {
    web_push: u16,
    notification: DeclarativeNotification<'a>,
}

#[derive(Serialize)]
struct DeclarativeNotification<'a> {
    title: &'a str,
    body: &'a str,
    navigate: &'a str,
}

pub fn build_declarative_payload(message: &Message<'_>) -> Result<Vec<u8>, Undeliverable> {
    let payload = serde_json::to_vec(&DeclarativePayload {
        web_push: DECLARATIVE_WEB_PUSH_MAGIC,
        notification: DeclarativeNotification {
            title: message.title,
            body: message.body,
            navigate: message.navigate,
        },
    })
    .map_err(|_| Undeliverable::Unavailable)?;

    if payload.len() > crypto::MAX_PLAINTEXT_BYTES {
        return Err(Undeliverable::Unavailable);
    }

    Ok(payload)
}

pub async fn deliver(owner_id: i64, message: &Message<'_>, budget: Duration) -> Result<Delivery, Undeliverable> {
    let push_key = laravel::resolve::<PushKey>()
        .await
        .map_err(|_| Undeliverable::Unavailable)?;
    let Some(signer) = push_key.signer.as_ref() else {
        return Err(Undeliverable::NotConfigured);
    };
    let transport = laravel::resolve::<dyn PushTransport>()
        .await
        .map_err(|_| Undeliverable::Unavailable)?;

    let subscriptions = PushSubscription::query()
        .use_write_connection()
        .filter(PushSubscription::user_id.eq(owner_id))
        .order_by(PushSubscription::id.asc())
        .get()
        .await
        .map_err(|_| Undeliverable::Unavailable)?;
    if subscriptions.is_empty() {
        return Ok(Delivery::NoRecipients);
    }

    let plaintext = build_declarative_payload(message)?;
    let subject = oauth::issuer();
    let now_unix = laravel::now().timestamp().as_second();

    let mut prepared = Vec::with_capacity(subscriptions.len());
    let mut local_failures = 0usize;

    for subscription in subscriptions {
        let Some(audience) = apple_origin(&subscription.endpoint) else {
            tracing::warn!(
                subscription_id = subscription.id,
                "Skipping non-Apple push subscription"
            );
            local_failures += 1;
            continue;
        };
        let (Some(ua_public), Some(auth_secret)) = (decoded(&subscription.p256dh), decoded(&subscription.auth)) else {
            tracing::warn!(
                subscription_id = subscription.id,
                "Skipping malformed push subscription keys"
            );
            local_failures += 1;
            continue;
        };
        let Ok(body) = crypto::encrypt(&ua_public, &auth_secret, &plaintext) else {
            tracing::warn!(subscription_id = subscription.id, "Could not encrypt push payload");
            local_failures += 1;
            continue;
        };
        let Ok(authorization) =
            vapid::authorization_header(&signer.pair, &signer.public, &audience, &subject, now_unix)
        else {
            tracing::warn!(subscription_id = subscription.id, "Could not sign VAPID header");
            local_failures += 1;
            continue;
        };

        prepared.push((
            subscription.id,
            subscription.revision,
            Outgoing {
                subscription_id: subscription.id,
                endpoint: Endpoint::new(subscription.endpoint),
                authorization,
                body,
            },
        ));
    }

    let mut accepted = 0usize;
    let mut uncertain = 0usize;
    let mut definite_errors = local_failures;
    let mut gone = Vec::new();
    let deadline = tokio::time::Instant::now() + budget;

    let mut deliveries = stream::iter(prepared)
        .map(|(id, revision, outgoing)| {
            let transport = transport.clone();
            async move {
                let answer = transport.send(outgoing).await;
                (id, revision, answer)
            }
        })
        .buffer_unordered(MAX_CONCURRENT_PUSHES);

    loop {
        match tokio::time::timeout_at(deadline, deliveries.next()).await {
            Ok(Some((id, revision, answer))) => match answer {
                Answer::Accepted => accepted += 1,
                Answer::Gone => gone.push((id, revision)),
                Answer::Unreachable(Unreached::Timeout | Unreached::Interrupted) => uncertain += 1,
                Answer::Unreachable(Unreached::Connect) | Answer::ServerError(_) | Answer::Rejected(_) => {
                    definite_errors += 1;
                }
            },
            Ok(None) => break,
            Err(_) => {
                uncertain += 1;
                break;
            }
        }
    }

    for (id, revision) in gone {
        if PushSubscription::query()
            .filter(
                PushSubscription::id.eq(id)
                    & PushSubscription::user_id.eq(owner_id)
                    & PushSubscription::revision.eq(revision),
            )
            .delete()
            .await
            .is_err()
        {
            tracing::warn!(subscription_id = id, "Could not remove dead push subscription");
        }
    }

    if accepted > 0 {
        Ok(Delivery::Sent)
    } else if uncertain > 0 {
        Ok(Delivery::TimedOut)
    } else if definite_errors > 0 {
        Ok(Delivery::Unreachable)
    } else {
        Ok(Delivery::NoRecipients)
    }
}

fn apple_origin(endpoint: &str) -> Option<String> {
    if !is_apple_endpoint(endpoint) {
        return None;
    }
    let url = Url::parse(endpoint).ok()?;
    let host = url.host_str()?;
    Some(format!("https://{host}"))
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
