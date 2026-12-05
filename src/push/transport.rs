use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use laravel::container::singleton;
use laravel::http::client::reqwest;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const PUSH_TTL_HEADER: &str = "86400";
const PUSH_URGENCY_HEADER: &str = "high";

#[derive(Clone)]
pub struct Endpoint(String);

impl Endpoint {
    pub fn new(url: String) -> Self {
        Self(url)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Endpoint(..)")
    }
}

pub struct Outgoing {
    pub subscription_id: i64,
    pub endpoint: Endpoint,
    pub authorization: String,
    pub body: Vec<u8>,
}

impl fmt::Debug for Outgoing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Outgoing")
            .field("subscription_id", &self.subscription_id)
            .field("endpoint", &self.endpoint)
            .field("authorization", &"..")
            .field("body_len", &self.body.len())
            .finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreached {
    Timeout,
    Connect,
    Interrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Accepted,
    Gone,
    ServerError(u16),
    Rejected(u16),
    Unreachable(Unreached),
}

pub trait PushTransport: Send + Sync + 'static {
    fn send(&self, outgoing: Outgoing) -> Pin<Box<dyn Future<Output = Answer> + Send + '_>>;
}

pub struct ApplePush {
    http: reqwest::Client,
}

impl ApplePush {
    pub fn new() -> laravel::Result<Self> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .https_only(true)
            .no_proxy()
            .timeout(REQUEST_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .map_err(|_| laravel::Error::msg("OS could not build the push HTTP client."))?;

        Ok(Self { http })
    }
}

#[singleton(as = dyn PushTransport)]
async fn apple_push() -> laravel::Result<ApplePush> {
    ApplePush::new()
}

impl PushTransport for ApplePush {
    fn send(&self, outgoing: Outgoing) -> Pin<Box<dyn Future<Output = Answer> + Send + '_>> {
        Box::pin(async move {
            let result = self
                .http
                .post(outgoing.endpoint.as_str())
                .header("authorization", &outgoing.authorization)
                .header("content-encoding", "aes128gcm")
                .header("content-type", "application/octet-stream")
                .header("ttl", PUSH_TTL_HEADER)
                .header("urgency", PUSH_URGENCY_HEADER)
                .body(outgoing.body)
                .send()
                .await;

            match result {
                Ok(response) => {
                    let status = response.status().as_u16();
                    let answer = classify_status(status);
                    if !matches!(answer, Answer::Accepted | Answer::Gone) {
                        let reason = read_safe_apple_reason(response).await;
                        tracing::warn!(
                            subscription_id = outgoing.subscription_id,
                            status,
                            reason = reason.as_deref().unwrap_or("unknown"),
                            "Push service did not accept notification"
                        );
                    }
                    answer
                }
                Err(error) => {
                    let kind = if error.is_timeout() {
                        Unreached::Timeout
                    } else if error.is_connect() {
                        Unreached::Connect
                    } else {
                        Unreached::Interrupted
                    };
                    tracing::warn!(
                        subscription_id = outgoing.subscription_id,
                        ?kind,
                        "Push service request failed"
                    );
                    Answer::Unreachable(kind)
                }
            }
        })
    }
}

pub fn classify_status(status: u16) -> Answer {
    match status {
        200..=299 => Answer::Accepted,
        404 | 410 => Answer::Gone,
        429 | 500..=599 => Answer::ServerError(status),
        other => Answer::Rejected(other),
    }
}

async fn read_safe_apple_reason(response: reqwest::Response) -> Option<String> {
    let bytes = response.bytes().await.ok()?;
    if bytes.len() > 2_048 {
        return None;
    }
    let body: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let reason = body.get("reason")?.as_str()?;
    let safe = !reason.is_empty() && reason.len() <= 64 && reason.bytes().all(|b| b.is_ascii_alphabetic());
    safe.then(|| reason.to_owned())
}
