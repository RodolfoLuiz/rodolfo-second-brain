use std::collections::BTreeMap;
use std::sync::Arc;

use cards::CardContent;

use crate::{CancelToken, CardTask, Concept, ConceptTask, ProviderId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    #[error("o provedor de LLM não está disponível")]
    Unavailable,
    #[error("o provedor de LLM não está autenticado")]
    NotAuthenticated,
    #[error("a cota do provedor acabou")]
    QuotaExhausted,
    #[error("o provedor não respondeu no tempo limite")]
    TimedOut,
    #[error("a tarefa foi cancelada")]
    Cancelled,
    #[error("o provedor devolveu uma resposta ilegível")]
    InvalidResponse,
    #[error("a resposta do provedor é grande demais")]
    TooLarge,
    #[error("a resposta do provedor está fora do esquema")]
    OffSchema,
    #[error("o provedor falhou")]
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardOutput {
    Cards(Vec<CardContent>),
    Delegated,
}

// Implementations enforce `config.timeout`, watch the token and have no tool beyond the card ones.
pub trait CardGenerator: Send + Sync {
    fn generate(&self, task: &CardTask, cancel: &CancelToken) -> Result<CardOutput, ProviderError>;
}

pub trait ConceptExtractor: Send + Sync {
    fn extract(&self, task: &ConceptTask, cancel: &CancelToken) -> Result<Vec<Concept>, ProviderError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("o provedor configurado é desconhecido: {}", .0.0)]
pub struct UnknownProvider(pub ProviderId);

#[derive(Clone, Default)]
pub struct Providers {
    cards: BTreeMap<String, Arc<dyn CardGenerator>>,
    concepts: BTreeMap<String, Arc<dyn ConceptExtractor>>,
}

impl Providers {
    pub fn register_cards(&mut self, id: &str, provider: Arc<dyn CardGenerator>) {
        self.cards.insert(id.to_owned(), provider);
    }

    pub fn register_concepts(&mut self, id: &str, provider: Arc<dyn ConceptExtractor>) {
        self.concepts.insert(id.to_owned(), provider);
    }

    pub fn cards(&self, id: &ProviderId) -> Result<&dyn CardGenerator, UnknownProvider> {
        let found = self.cards.get(&id.0);
        found.map(AsRef::as_ref).ok_or_else(|| UnknownProvider(id.clone()))
    }

    pub fn concepts(&self, id: &ProviderId) -> Result<&dyn ConceptExtractor, UnknownProvider> {
        let found = self.concepts.get(&id.0);
        found.map(AsRef::as_ref).ok_or_else(|| UnknownProvider(id.clone()))
    }
}
