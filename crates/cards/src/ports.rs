use kernel::SpaceId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudyState {
    ActiveStudy,
    ArchivedStudy,
    NotStudy,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StudiesError {
    #[error("espaço não encontrado")]
    NotFound,
    #[error("falha ao consultar os espaços: {0}")]
    Unavailable(String),
}

pub trait Studies: Send + Sync {
    fn state(&self, space: SpaceId) -> Result<StudyState, StudiesError>;
    fn active_studies(&self) -> Result<Vec<SpaceId>, StudiesError>;
}

// Closeness by meaning, when a model is at hand. `prepare` may take seconds; `vector` never waits.
pub trait Meaning: Send + Sync {
    fn prepare(&self, texts: &[String]);
    fn vector(&self, text: &str) -> Option<Vec<f32>>;
}
