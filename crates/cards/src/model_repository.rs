use kernel::SpaceId;
use time::OffsetDateTime;

use crate::{Activation, Evaluation};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ModelRepositoryError {
    #[error("falha ao acessar os modelos de memória: {0}")]
    Storage(String),
}

pub trait ModelRepository: Send + Sync {
    // Adjustment is on for a study that never chose.
    fn automatic(&self, space: SpaceId) -> Result<bool, ModelRepositoryError>;
    fn set_automatic(&self, space: SpaceId, on: bool) -> Result<(), ModelRepositoryError>;
    // The last time a training was started, whether or not it ended in an evaluation.
    fn last_attempt(&self, space: SpaceId) -> Result<Option<OffsetDateTime>, ModelRepositoryError>;
    fn set_last_attempt(&self, space: SpaceId, at: OffsetDateTime) -> Result<(), ModelRepositoryError>;
    // Oldest first.
    fn evaluations(&self, space: SpaceId) -> Result<Vec<Evaluation>, ModelRepositoryError>;
    // Of every study, in recording order.
    fn activations(&self) -> Result<Vec<Activation>, ModelRepositoryError>;
    // Both writes keep the versions they name; a version never changes, and a refusal writes nothing.
    fn activate(&self, activation: &Activation) -> Result<(), ModelRepositoryError>;
    // Atomic.
    fn record(&self, evaluation: &Evaluation, activation: Option<&Activation>) -> Result<(), ModelRepositoryError>;
}
