use std::time::Duration;

use laravel::cache;
use laravel::container::singleton;
use laravel::http::client::{Client, reqwest};
use laravel::stream::TryStreamExt;
use laravel::time::civil;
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

    async fn call(
        &self,
        settings: &Settings,
        request: &EmbeddingsRequest,
    ) -> Result<RawEmbeddings, (AiError, Option<Duration>)> {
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
            return Err((AiError::Unavailable, None));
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
                return Err((AiError::Unavailable, None));
            };
            let Some(chunk) = next else {
                break;
            };
            if received.len() + chunk.len() > cap {
                return Err((AiError::Malformed, None));
            }
            received.extend_from_slice(&chunk);
        }

        decode(&received, request.inputs.len(), &settings.model).map_err(|error| (error, None))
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

            let result = match tokio::time::timeout(request.timeout, self.call(&settings, &request)).await {
                Ok(result) => result,
                Err(_) => Err((AiError::Unavailable, None)),
            };
            match result {
                Ok(embeddings) => Ok(embeddings),
                Err((error, wait)) => {
                    match error {
                        AiError::RateLimited(after) => cool_down(after.or(wait).unwrap_or(DEFAULT_COOL_DOWN)).await,
                        AiError::Unavailable => cool_down(wait.unwrap_or(DEFAULT_COOL_DOWN)).await,
                        AiError::NotConfigured | AiError::Rejected | AiError::Malformed => {}
                    }
                    tracing::warn!(reason = reason(error), "OpenRouter didn't return embeddings");
                    Err(error)
                }
            }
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
        if ai.embeddings_dimensions == Some(0) {
            tracing::warn!("OS ignores OpenRouter because AI_EMBEDDINGS_DIMENSIONS must be at least 1");
            return None;
        }
        let dimensions = ai.embeddings_dimensions;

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

    let answered = wire
        .model
        .as_deref()
        .map(str::trim)
        .filter(|answered| !answered.is_empty())
        .ok_or(AiError::Malformed)?;
    if answered != model {
        return Err(AiError::Malformed);
    }

    Ok(RawEmbeddings {
        vectors,
        model: ModelRef {
            provider: PROVIDER.to_owned(),
            model: answered.to_owned(),
        },
        usage: Usage {
            tokens: wire
                .usage
                .and_then(|usage| usage.total_tokens.or(usage.prompt_tokens))
                .unwrap_or(0),
        },
    })
}

fn refusal(status: u16, retry_after: Option<&str>) -> (AiError, Option<Duration>) {
    match status {
        429 => {
            let wait = retry_after.and_then(parse_retry_after).unwrap_or(DEFAULT_COOL_DOWN);
            (AiError::RateLimited(Some(wait)), Some(wait))
        }
        503 => {
            let wait = retry_after.and_then(parse_retry_after);
            match wait {
                Some(wait) => (AiError::RateLimited(Some(wait)), Some(wait)),
                None => (AiError::Unavailable, None),
            }
        }
        408 | 500..=599 => (AiError::Unavailable, None),
        _ => (AiError::Rejected, None),
    }
}

fn parse_retry_after(raw: &str) -> Option<Duration> {
    let trimmed = raw.trim();
    if let Ok(seconds) = trimmed.parse::<u64>() {
        return (seconds > 0).then(|| Duration::from_secs(seconds.clamp(1, MAX_COOL_DOWN_SECONDS)));
    }

    let target = parse_http_date(trimmed)?;
    let delta = target - laravel::now().timestamp().as_second();
    if delta <= 0 {
        return None;
    }
    let seconds = u64::try_from(delta).ok()?;
    Some(Duration::from_secs(seconds.clamp(1, MAX_COOL_DOWN_SECONDS)))
}

fn parse_http_date(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if let Some((_, rest)) = trimmed.split_once(", ") {
        let parts: Vec<&str> = rest.split_whitespace().collect();
        if parts.len() == 5 && parts[4] == "GMT" {
            let day: i8 = parts[0].parse().ok()?;
            let month = parse_month(parts[1])?;
            let year: i16 = parts[2].parse().ok()?;
            let (hour, minute, second) = parse_hms(parts[3])?;
            return utc_second(year, month, day, hour, minute, second);
        }
        if parts.len() == 3 && parts[2] == "GMT" {
            let date_parts: Vec<&str> = parts[0].split('-').collect();
            if date_parts.len() != 3 {
                return None;
            }
            let day: i8 = date_parts[0].parse().ok()?;
            let month = parse_month(date_parts[1])?;
            let short_year: i16 = date_parts[2].parse().ok()?;
            if !(0..=99).contains(&short_year) {
                return None;
            }
            let now_year = laravel::now()
                .timestamp()
                .to_zoned_datetime(laravel::time::tz::TimeZone::UTC)
                .year();
            let century = (now_year / 100) * 100;
            let mut year = century + short_year;
            if year > now_year + 50 {
                year -= 100;
            } else if year < now_year - 50 {
                year += 100;
            }
            let (hour, minute, second) = parse_hms(parts[1])?;
            return utc_second(year, month, day, hour, minute, second);
        }
        return None;
    }

    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    if parts.len() == 5 {
        let month = parse_month(parts[1])?;
        let day: i8 = parts[2].parse().ok()?;
        let (hour, minute, second) = parse_hms(parts[3])?;
        let year: i16 = parts[4].parse().ok()?;
        return utc_second(year, month, day, hour, minute, second);
    }

    None
}

fn parse_month(name: &str) -> Option<i8> {
    match name {
        "Jan" => Some(1),
        "Feb" => Some(2),
        "Mar" => Some(3),
        "Apr" => Some(4),
        "May" => Some(5),
        "Jun" => Some(6),
        "Jul" => Some(7),
        "Aug" => Some(8),
        "Sep" => Some(9),
        "Oct" => Some(10),
        "Nov" => Some(11),
        "Dec" => Some(12),
        _ => None,
    }
}

fn parse_hms(raw: &str) -> Option<(i8, i8, i8)> {
    let parts: Vec<&str> = raw.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    Some((parts[0].parse().ok()?, parts[1].parse().ok()?, parts[2].parse().ok()?))
}

fn utc_second(year: i16, month: i8, day: i8, hour: i8, minute: i8, second: i8) -> Option<i64> {
    let dt = civil::DateTime::new(year, month, day, hour, minute, second, 0).ok()?;
    let ts = laravel::time::tz::TimeZone::UTC.to_timestamp(dt).ok()?;
    Some(ts.as_second())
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
