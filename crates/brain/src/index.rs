use kernel::{ChunkId, SourceRef, SpaceId};
use spaces::SearchScope;

use crate::{Chunk, Model, ModelName, SpaceHits};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IndexError {
    #[error("o trecho pertence a outro espaço ou a outra origem")]
    WrongOwner,
    #[error("modelo de embeddings desconhecido")]
    UnknownModel,
    #[error("o modelo já foi registrado com outro número de dimensões")]
    ModelMismatch,
    #[error("o vetor não serve ao modelo: dimensões erradas ou valores inválidos")]
    InvalidVector,
    #[error("faltam vetores de {missing} trechos para trocar de modelo")]
    Incomplete { missing: usize },
    #[error("falha no índice do brain: {0}")]
    Storage(String),
}

// Reading takes a `SearchScope`, so no caller can name the spaces it sees. Writing names the single owner.
pub trait ChunkIndex: Send + Sync {
    // The excerpts of a source are replaced as a whole; those with the same hash keep id and vectors. Safe to repeat.
    fn replace(&self, space: SpaceId, source: &SourceRef, chunks: &[Chunk]) -> Result<(), IndexError>;
    fn remove(&self, space: SpaceId, source: &SourceRef) -> Result<(), IndexError>;
    // Lets the owner of one space find what it has to retire.
    fn sources(&self, space: SpaceId) -> Result<Vec<SourceRef>, IndexError>;
    fn chunks(&self, scope: &SearchScope, ids: &[ChunkId]) -> Result<Vec<Chunk>, IndexError>;
    fn search_text(&self, scope: &SearchScope, question: &str, limit: usize) -> Result<Vec<SpaceHits>, IndexError>;

    fn register_model(&self, model: &Model) -> Result<(), IndexError>;
    fn missing_vectors(&self, space: SpaceId, model: &ModelName, limit: usize) -> Result<Vec<Chunk>, IndexError>;
    // A vector is kept only if the excerpt still has the title, headings and body it was computed from.
    fn store_vectors(&self, space: SpaceId, model: &ModelName, vectors: &[(Chunk, Vec<f32>)])
    -> Result<(), IndexError>;
    fn activate_model(&self, model: &ModelName) -> Result<(), IndexError>;
    fn active_model(&self) -> Result<Option<Model>, IndexError>;
    fn search_vectors(
        &self,
        scope: &SearchScope,
        model: &ModelName,
        vector: &[f32],
        limit: usize,
    ) -> Result<Vec<SpaceHits>, IndexError>;
}
