use time::OffsetDateTime;

use crate::{MemoryModel, Rating, UnitId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PastReview {
    pub at: OffsetDateTime,
    pub rating: Rating,
}

// The answers of one unit that were not undone, oldest first; never any card content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewSequence {
    pub unit: UnitId,
    pub reviews: Vec<PastReview>,
}

#[derive(Debug, Clone)]
pub struct Trial<'a> {
    pub study: &'a [ReviewSequence],
    pub others: &'a [ReviewSequence],
    // Nothing at or after this instant may be trained on; the study's reviews from it on are the validation.
    pub cut: OffsetDateTime,
    pub active: &'a MemoryModel,
}

// Candidate log loss minus active log loss, with its 97.5% interval.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Difference {
    pub mean: f64,
    pub low: f64,
    pub high: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candidate {
    pub log_loss: f64,
    pub difference: Difference,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Comparison {
    pub active_log_loss: f64,
    pub general: Candidate,
    pub study: Candidate,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fitted {
    pub algorithm: String,
    pub parameters: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TrainerError {
    #[error("o modelo ativo é inválido ou não é suportado")]
    InvalidModel,
    #[error("não há revisões suficientes para treinar ou comparar")]
    NotEnoughData,
    #[error("falha ao treinar o modelo de memória: {0}")]
    Failed(String),
}

pub trait ModelTrainer: Send + Sync {
    fn compare(&self, trial: Trial<'_>) -> Result<Comparison, TrainerError>;
    fn fit(&self, sequences: &[ReviewSequence]) -> Result<Fitted, TrainerError>;
}
