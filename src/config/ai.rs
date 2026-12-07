use std::convert::Infallible;
use std::fmt;
use std::str::FromStr;

use laravel::config::Section;

pub const DEFAULT_EMBEDDINGS_MODEL: &str = "baai/bge-m3";
pub const DEFAULT_NOTES_MIN_SIMILARITY: f64 = 0.35;

#[derive(Clone, Section)]
pub struct Ai {
    #[env("OPENROUTER_API_KEY")]
    pub openrouter_key: Option<Secret>,
    #[env("OPENROUTER_BASE_URL")]
    pub openrouter_base_url: Option<String>,
    #[env("AI_EMBEDDINGS_MODEL")]
    pub embeddings_model: Option<String>,
    #[env("AI_EMBEDDINGS_DIMENSIONS")]
    pub embeddings_dimensions: Option<u32>,
    #[env("AI_NOTES_MIN_SIMILARITY")]
    pub notes_min_similarity: Option<f64>,
}

impl Ai {
    pub fn embeddings_model(&self) -> &str {
        self.embeddings_model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .unwrap_or(DEFAULT_EMBEDDINGS_MODEL)
    }

    pub fn notes_min_similarity(&self) -> f64 {
        self.notes_min_similarity
            .filter(|value| value.is_finite() && (-1.0..=1.0).contains(value))
            .unwrap_or(DEFAULT_NOTES_MIN_SIMILARITY)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_blank(&self) -> bool {
        self.0.trim().is_empty()
    }
}

impl FromStr for Secret {
    type Err = Infallible;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Ok(Self(value.trim().to_owned()))
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}
