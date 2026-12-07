use std::time::Duration;

use laravel::cache;
use laravel::container::singleton;
use laravel::http::client::{Client, reqwest};
use laravel::stream::TryStreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use super::{
    AiError, Embedded, EmbeddingProfile, EmbeddingsGateway, EmbeddingsRequest, ModelRef, RawEmbeddings, Usage,
};
use crate::config::ai::{Ai, Secret};

pub const PROVIDER: &str = "openrouter";
pub const DEFAULT_BASE_URL: &str = "https://openrouter.ai/api/v1";
pub const BREAKER_KEY: &str = "ai:openrouter:open_until";
pub const DEFAULT_COOL_DOWN: Duration = Duration::from_secs(60);
const MAX_COOL_DOWN_SECONDS: u64 = 3_600;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const RESPONSE_BASE_BYTES: usize = 64 * 1024;
const RESPONSE_BYTES_PER_INPUT: usize = 160 * 1024;

pub struct OpenRouter {
    http: Client,
}

impl OpenRouter {
    pub fn new() -> Self {
        Self {
            http: Client::new()
                .timeout(REQUEST_TIMEOUT)
                .connect_timeout(CONNECT_TIMEOUT)
                .configure_transport(|transport| transport.redirect(reqwest::redirect::Policy::none())),
        }
    }

    async fn call(&self, settings: &Settings, request: &EmbeddingsRequest) -> Result<RawEmbeddings, AiError> {
        let mut body = json!({
            "model": settings.model,
            "input": request.inputs,
            "encoding_format": "float",
            "provider": { "data_collection": "deny" }
        });
        if let (Some(dimensions), Value::Object(fields)) = (request.dimensions, &mut body) {
            fields.insert("dimensions".to_owned(), json!(dimensions));
        }

        let Ok(response) = self
            .http
            .post(settings.endpoint.as_str())
            .token(settings.key.expose())
            .accept_json()
            .json(body)
            .stream()
            .await
        else {
            return Err(AiError::Unavailable);
        };
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(refusal(status, response.header("retry-after")));
        }

        let cap = RESPONSE_BASE_BYTES + RESPONSE_BYTES_PER_INPUT * request.inputs.len();
        let mut received: Vec<u8> = Vec::new();
        let mut chunks = response.chunks();
        loop {
            let Ok(next) = chunks.try_next().await else {
                return Err(AiError::Unavailable);
            };
            let Some(chunk) = next else {
                break;
            };
            if received.len() + chunk.len() > cap {
                return Err(AiError::Malformed);
            }
            received.extend_from_slice(&chunk);
        }

        decode(&received, request.inputs.len(), &settings.model)
    }
}

impl Default for OpenRouter {
    fn default() -> Self {
        Self::new()
    }
}

#[singleton(as = dyn EmbeddingsGateway)]
async fn openrouter() -> laravel::Result<OpenRouter> {
    Ok(OpenRouter::new())
}

impl EmbeddingsGateway for OpenRouter {
    fn profile(&self) -> Option<EmbeddingProfile> {
        Settings::current().map(|settings| settings.profile())
    }

    fn embed(&self, request: EmbeddingsRequest) -> Embedded<'_> {
        Box::pin(async move {
            let Some(settings) = Settings::current() else {
                return Err(AiError::NotConfigured);
            };
            if is_cooling_down().await {
                return Err(AiError::Unavailable);
            }

            let result = self.call(&settings, &request).await;
            if let Err(error) = result.as_ref() {
                match *error {
                    AiError::RateLimited(after) => cool_down(after.unwrap_or(DEFAULT_COOL_DOWN)).await,
                    AiError::Unavailable => cool_down(DEFAULT_COOL_DOWN).await,
                    AiError::NotConfigured | AiError::Rejected | AiError::Malformed => {}
                }
                tracing::warn!(reason = reason(*error), "OpenRouter didn't return embeddings");
            }
            result
        })
    }
}

pub fn endpoint(base: Option<&str>) -> Option<String> {
    let base = base
        .map(str::trim)
        .filter(|base| !base.is_empty())
        .unwrap_or(DEFAULT_BASE_URL);
    let url = Url::parse(base).ok()?;
    let path = url.path().trim_end_matches('/');
    let well_formed = url.scheme() == "https"
        && url.host_str().is_some_and(|host| !host.is_empty())
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && (path.is_empty() || path == "/api/v1");
    if !well_formed {
        return None;
    }

    let origin = url.origin().ascii_serialization();
    Some(format!("{origin}{path}/embeddings"))
}

struct Settings {
    key: Secret,
    endpoint: String,
    model: String,
    dimensions: Option<u32>,
}

impl Settings {
    fn current() -> Option<Self> {
        let config = laravel::config();
        let ai = config.section::<Ai>();
        let key = ai.openrouter_key.clone().filter(|key| !key.is_blank())?;
        let model = ai
            .embeddings_model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())?
            .to_owned();
        let Some(endpoint) = endpoint(ai.openrouter_base_url.as_deref()) else {
            tracing::warn!(
                "OS ignores OpenRouter because OPENROUTER_BASE_URL isn't an HTTPS origin with an empty or /api/v1 path"
            );
            return None;
        };
        let dimensions = ai.embeddings_dimensions.filter(|dimensions| *dimensions > 0);

        Some(Self {
            key,
            endpoint,
            model,
            dimensions,
        })
    }

    fn profile(&self) -> EmbeddingProfile {
        EmbeddingProfile {
            provider: PROVIDER.to_owned(),
            endpoint: self.endpoint.clone(),
            model: self.model.clone(),
            dimensions: self.dimensions,
        }
    }
}

#[derive(Deserialize)]
struct Wire {
    data: Vec<WireItem>,
    model: Option<String>,
    usage: Option<WireUsage>,
}

#[derive(Deserialize)]
struct WireItem {
    index: usize,
    embedding: Vec<f64>,
}

#[derive(Deserialize)]
struct WireUsage {
    prompt_tokens: Option<u64>,
    total_tokens: Option<u64>,
}

fn decode(body: &[u8], count: usize, model: &str) -> Result<RawEmbeddings, AiError> {
    let wire: Wire = serde_json::from_slice(body).map_err(|_| AiError::Malformed)?;
    if wire.data.len() != count {
        return Err(AiError::Malformed);
    }

    let mut slots: Vec<Option<Vec<f64>>> = vec![None; count];
    for item in wire.data {
        let slot = slots.get_mut(item.index).ok_or(AiError::Malformed)?;
        if slot.is_some() {
            return Err(AiError::Malformed);
        }
        *slot = Some(item.embedding);
    }
    let vectors = slots
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or(AiError::Malformed)?;

    Ok(RawEmbeddings {
        vectors,
        model: ModelRef {
            provider: PROVIDER.to_owned(),
            model: wire
                .model
                .filter(|answered| !answered.trim().is_empty())
                .unwrap_or_else(|| model.to_owned()),
        },
        usage: Usage {
            tokens: wire
                .usage
                .and_then(|usage| usage.total_tokens.or(usage.prompt_tokens))
                .unwrap_or(0),
        },
    })
}

fn refusal(status: u16, retry_after: Option<&str>) -> AiError {
    match status {
        429 => AiError::RateLimited(Some(cool_down_for(retry_after))),
        408 | 500..=599 => AiError::Unavailable,
        _ => AiError::Rejected,
    }
}

fn cool_down_for(retry_after: Option<&str>) -> Duration {
    retry_after
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|seconds| (1..=MAX_COOL_DOWN_SECONDS).contains(seconds))
        .map_or(DEFAULT_COOL_DOWN, Duration::from_secs)
}

const fn reason(error: AiError) -> &'static str {
    match error {
        AiError::NotConfigured => "not_configured",
        AiError::Unavailable => "unavailable",
        AiError::RateLimited(_) => "rate_limited",
        AiError::Rejected => "rejected",
        AiError::Malformed => "malformed",
    }
}

async fn is_cooling_down() -> bool {
    let now = laravel::now().timestamp().as_second();
    matches!(cache::get::<i64>(BREAKER_KEY).await, Ok(Some(until)) if until > now)
}

async fn cool_down(duration: Duration) {
    let seconds = duration.as_secs().clamp(1, MAX_COOL_DOWN_SECONDS);
    let until = laravel::now().timestamp().as_second() + i64::try_from(seconds).unwrap_or(60);
    if cache::put(BREAKER_KEY, until, Duration::from_secs(seconds))
        .await
        .is_err()
    {
        tracing::warn!("OS could not record that OpenRouter is cooling down");
    }
}
