use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};

use super::{
    AiError, Embedded, EmbeddingProfile, EmbeddingsGateway, EmbeddingsRequest, ModelRef, RawEmbeddings, Usage,
};
use crate::modules::notes::text;

pub const FAKE_PROVIDER: &str = "fake";
pub const FAKE_ENDPOINT: &str = "fake://concepts";
pub const FAKE_MODEL: &str = "concepts-v1";
pub const FAKE_DIMENSIONS: u32 = 32;
const UNKNOWN_WORD_WEIGHT: f64 = 0.05;

const CONCEPTS: [&[&str]; 10] = [
    &[
        "dog", "dogs", "puppy", "perro", "perra", "perros", "cachorro", "cao", "caes",
    ],
    &[
        "vet",
        "veterinarian",
        "veterinary",
        "veterinario",
        "veterinaria",
        "rabies",
        "rabia",
        "raiva",
        "vaccine",
        "vacuna",
        "vacina",
        "shot",
    ],
    &["appointment", "cita", "consulta", "agendamento", "booking", "reserva"],
    &[
        "budget",
        "presupuesto",
        "orcamento",
        "expenses",
        "gastos",
        "despesas",
        "money",
        "dinero",
        "dinheiro",
    ],
    &[
        "trip", "travel", "viaje", "viagem", "flight", "vuelo", "voo", "beach", "playa", "praia",
    ],
    &[
        "recipe", "receta", "receita", "cook", "cocinar", "cozinhar", "soup", "sopa",
    ],
    &["doctor", "medico", "hospital", "medicine", "medicina", "remedio"],
    &["garden", "jardin", "jardim", "plants", "plantas", "flowers", "flores"],
    &[
        "car",
        "coche",
        "carro",
        "auto",
        "mechanic",
        "mecanico",
        "tires",
        "neumaticos",
        "pneus",
    ],
    &[
        "birthday",
        "cumpleanos",
        "aniversario",
        "party",
        "fiesta",
        "festa",
        "gift",
        "regalo",
        "presente",
    ],
];

type Hook = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

#[derive(Default)]
struct State {
    model: Option<String>,
    unconfigured: bool,
    failure: Option<AiError>,
    rejected_marker: Option<String>,
    requests: Vec<EmbeddingsRequest>,
    before_answer: Option<Hook>,
}

#[derive(Default)]
pub struct FakeEmbeddings {
    state: Mutex<State>,
}

impl FakeEmbeddings {
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_model(self, model: &str) -> Self {
        self.lock().model = Some(model.to_owned());
        self
    }

    #[must_use]
    pub fn unconfigured(self) -> Self {
        self.lock().unconfigured = true;
        self
    }

    pub fn fail_with(&self, error: AiError) {
        self.lock().failure = Some(error);
    }

    pub fn reject_inputs_containing(&self, marker: &str) {
        self.lock().rejected_marker = Some(marker.to_owned());
    }

    pub fn recover(&self) {
        self.lock().failure = None;
    }

    pub fn before_answer<F, Fut>(&self, hook: F)
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.lock().before_answer = Some(Arc::new(move || Box::pin(hook())));
    }

    pub fn calls(&self) -> usize {
        self.lock().requests.len()
    }

    pub fn inputs(&self) -> Vec<Vec<String>> {
        self.lock()
            .requests
            .iter()
            .map(|request| request.inputs.clone())
            .collect()
    }

    pub fn vector(input: &str, dimensions: u32) -> Vec<f64> {
        let width = usize::try_from(dimensions.max(1)).unwrap_or(1);
        let mut vector = vec![0.0; width];
        for word in text::fold(input).split(|ch: char| !ch.is_alphanumeric()) {
            if word.is_empty() {
                continue;
            }
            match CONCEPTS.iter().position(|words| words.contains(&word)) {
                Some(axis) => vector[axis % width] += 1.0,
                None => {
                    let tail = width.saturating_sub(CONCEPTS.len());
                    let slot = if tail > 0 {
                        CONCEPTS.len() + hashed(word) % tail
                    } else {
                        hashed(word) % width
                    };
                    vector[slot] += UNKNOWN_WORD_WEIGHT;
                }
            }
        }
        if vector.iter().all(|value| *value == 0.0) {
            vector[width - 1] = 1.0;
        }
        vector
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn model(&self) -> String {
        self.lock().model.clone().unwrap_or_else(|| FAKE_MODEL.to_owned())
    }
}

impl EmbeddingsGateway for FakeEmbeddings {
    fn profile(&self) -> Option<EmbeddingProfile> {
        if self.lock().unconfigured {
            return None;
        }
        Some(EmbeddingProfile {
            provider: FAKE_PROVIDER.to_owned(),
            endpoint: FAKE_ENDPOINT.to_owned(),
            model: self.model(),
            dimensions: Some(FAKE_DIMENSIONS),
        })
    }

    fn embed(&self, request: EmbeddingsRequest) -> Embedded<'_> {
        let (failure, hook) = {
            let mut state = self.lock();
            state.requests.push(request.clone());
            let rejected = state
                .rejected_marker
                .as_deref()
                .is_some_and(|marker| request.inputs.iter().any(|input| input.contains(marker)));
            let failure = if rejected {
                Some(AiError::Rejected)
            } else {
                state.failure
            };
            (failure, state.before_answer.take())
        };
        let model = self.model();

        Box::pin(async move {
            if let Some(hook) = hook {
                hook().await;
            }
            if let Some(error) = failure {
                return Err(error);
            }
            let dimensions = request.dimensions.unwrap_or(FAKE_DIMENSIONS);
            Ok(RawEmbeddings {
                vectors: request
                    .inputs
                    .iter()
                    .map(|input| Self::vector(input, dimensions))
                    .collect(),
                model: ModelRef {
                    provider: FAKE_PROVIDER.to_owned(),
                    model,
                },
                usage: Usage {
                    tokens: u64::try_from(request.inputs.len()).unwrap_or(u64::MAX),
                },
            })
        })
    }
}

fn hashed(word: &str) -> usize {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in word.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    usize::try_from(hash % 1_000_003).unwrap_or(0)
}
