pub mod openrouter;
pub mod testing;

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use laravel::container::Inject;
use testing::FakeEmbeddings;

const DEFAULT_BUDGET: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EmbeddingProfile {
    pub provider: String,
    pub endpoint: String,
    pub model: String,
    pub dimensions: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelRef {
    pub provider: String,
    pub model: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub tokens: u64,
}

#[derive(Clone, Debug)]
pub struct EmbeddingsResponse {
    pub embeddings: Vec<Vec<f32>>,
    pub model: ModelRef,
    pub usage: Usage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AiError {
    #[error("AI isn't configured on this OS.")]
    NotConfigured,
    #[error("The AI provider is unavailable right now.")]
    Unavailable,
    #[error("The AI provider is limiting requests right now.")]
    RateLimited(Option<Duration>),
    #[error("The AI provider rejected the request.")]
    Rejected,
    #[error("The AI provider answered with something OS can't use.")]
    Malformed,
}

impl AiError {
    pub const fn is_transient(self) -> bool {
        matches!(self, Self::Unavailable | Self::RateLimited(_))
    }
}

#[derive(Clone)]
pub struct EmbeddingsRequest {
    pub inputs: Vec<String>,
    pub dimensions: Option<u32>,
    pub timeout: Duration,
}

impl fmt::Debug for EmbeddingsRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EmbeddingsRequest")
            .field("inputs", &format_args!("[redacted; {}]", self.inputs.len()))
            .field("dimensions", &self.dimensions)
            .field("timeout", &self.timeout)
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct RawEmbeddings {
    pub vectors: Vec<Vec<f64>>,
    pub model: ModelRef,
    pub usage: Usage,
}

pub type Embedded<'a> = Pin<Box<dyn Future<Output = Result<RawEmbeddings, AiError>> + Send + 'a>>;

pub trait EmbeddingsGateway: Send + Sync + 'static {
    fn profile(&self) -> Option<EmbeddingProfile>;

    fn embed(&self, request: EmbeddingsRequest) -> Embedded<'_>;
}

#[derive(Clone)]
pub struct Embeddings {
    inputs: Vec<String>,
    dimensions: Option<u32>,
    budget: Duration,
}

impl fmt::Debug for Embeddings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Embeddings")
            .field("inputs", &format_args!("[redacted; {}]", self.inputs.len()))
            .field("dimensions", &self.dimensions)
            .field("budget", &self.budget)
            .finish()
    }
}

impl Embeddings {
    pub fn of<I, S>(inputs: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            inputs: inputs.into_iter().map(Into::into).collect(),
            dimensions: None,
            budget: DEFAULT_BUDGET,
        }
    }

    #[must_use]
    pub const fn dimensions(mut self, dimensions: u32) -> Self {
        self.dimensions = Some(dimensions);
        self
    }

    #[must_use]
    pub const fn timeout(mut self, budget: Duration) -> Self {
        self.budget = budget;
        self
    }

    pub fn fake() -> FakeEmbeddings {
        FakeEmbeddings::new()
    }

    pub async fn profile() -> Option<EmbeddingProfile> {
        gateway().await.ok()?.profile()
    }

    pub async fn generate(self) -> Result<EmbeddingsResponse, AiError> {
        let gateway = gateway().await?;
        let profile = gateway.profile().ok_or(AiError::NotConfigured)?;
        self.send(&*gateway, &profile).await
    }

    pub async fn generate_with(self, profile: &EmbeddingProfile) -> Result<EmbeddingsResponse, AiError> {
        let gateway = gateway().await?;
        if gateway.profile().as_ref() != Some(profile) {
            return Err(AiError::NotConfigured);
        }
        self.send(&*gateway, profile).await
    }

    async fn send(
        self,
        gateway: &dyn EmbeddingsGateway,
        profile: &EmbeddingProfile,
    ) -> Result<EmbeddingsResponse, AiError> {
        let count = self.inputs.len();
        let dimensions = self.dimensions.or(profile.dimensions);
        if dimensions == Some(0) {
            return Err(AiError::Malformed);
        }
        if count == 0 {
            return Ok(EmbeddingsResponse {
                embeddings: Vec::new(),
                model: ModelRef {
                    provider: profile.provider.clone(),
                    model: profile.model.clone(),
                },
                usage: Usage::default(),
            });
        }

        let request = EmbeddingsRequest {
            inputs: self.inputs,
            dimensions,
            timeout: self.budget,
        };
        let raw = tokio::time::timeout(self.budget + Duration::from_secs(1), gateway.embed(request))
            .await
            .map_err(|_| AiError::Unavailable)??;

        Ok(EmbeddingsResponse {
            embeddings: normalized(raw.vectors, count, dimensions)?,
            model: raw.model,
            usage: raw.usage,
        })
    }
}

async fn gateway() -> Result<Inject<dyn EmbeddingsGateway>, AiError> {
    laravel::resolve::<dyn EmbeddingsGateway>().await.map_err(|error| {
        tracing::error!(%error, "OS could not resolve its embeddings gateway");
        AiError::NotConfigured
    })
}

fn normalized(vectors: Vec<Vec<f64>>, count: usize, dimensions: Option<u32>) -> Result<Vec<Vec<f32>>, AiError> {
    if vectors.len() != count {
        return Err(AiError::Malformed);
    }
    let width = match dimensions {
        Some(dimensions) => usize::try_from(dimensions).map_err(|_| AiError::Malformed)?,
        None => vectors.first().map_or(0, Vec::len),
    };
    if width == 0 {
        return Err(AiError::Malformed);
    }

    vectors
        .into_iter()
        .map(|vector| {
            if vector.len() != width || vector.iter().any(|value| !value.is_finite()) {
                return Err(AiError::Malformed);
            }
            let scale = vector.iter().map(|value| value.abs()).fold(0.0_f64, f64::max);
            if !scale.is_finite() || scale == 0.0 {
                return Err(AiError::Malformed);
            }
            let scaled_norm = vector
                .iter()
                .map(|value| {
                    let ratio = value / scale;
                    ratio * ratio
                })
                .sum::<f64>()
                .sqrt();
            if !scaled_norm.is_finite() || scaled_norm == 0.0 {
                return Err(AiError::Malformed);
            }
            let unit: Vec<f32> = vector
                .iter()
                .map(|value| ((value / scale) / scaled_norm) as f32)
                .collect();
            if unit.iter().any(|value| !value.is_finite()) {
                return Err(AiError::Malformed);
            }
            Ok(unit)
        })
        .collect()
}
