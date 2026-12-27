use std::collections::BTreeSet;

use kernel::{CardId, SpaceId};

use crate::{Card, CardState, LogEntry, MemoryModel, StudyDay, StudyOptions, UnitId};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CardRepositoryError {
    #[error("já existe um registro com esse identificador")]
    DuplicateId,
    #[error("registro não encontrado")]
    NotFound,
    #[error("o registro foi alterado por outra gravação")]
    Conflict,
    #[error("falha ao acessar os cards: {0}")]
    Storage(String),
}

#[derive(Debug, Clone, Copy)]
pub struct Commit<'a> {
    pub entry: &'a LogEntry,
    // The state left by the entry; `None` makes the unit new again.
    pub state: Option<&'a CardState>,
    pub model: &'a MemoryModel,
    pub card_revision: Option<u64>,
}

pub trait CardRepository: Send + Sync {
    fn insert(&self, card: &Card) -> Result<(), CardRepositoryError>;
    // Only content, suspension, deletion, update time and revision may change.
    fn update(&self, card: &Card, expected: u64) -> Result<(), CardRepositoryError>;
    // Deleted cards are returned too.
    fn find(&self, space: SpaceId, id: CardId) -> Result<Option<Card>, CardRepositoryError>;
    // Without deleted cards; oldest first, then by identifier.
    fn cards(&self, space: SpaceId) -> Result<Vec<Card>, CardRepositoryError>;
    fn options(&self, space: SpaceId) -> Result<Option<StudyOptions>, CardRepositoryError>;
    fn set_options(&self, space: SpaceId, options: StudyOptions) -> Result<(), CardRepositoryError>;
    fn states(&self, space: SpaceId) -> Result<Vec<(UnitId, CardState)>, CardRepositoryError>;
    fn state(&self, space: SpaceId, unit: UnitId) -> Result<Option<CardState>, CardRepositoryError>;
    // In recording order, undone answers and undo records included.
    fn unit_history(&self, space: SpaceId, unit: UnitId) -> Result<Vec<LogEntry>, CardRepositoryError>;
    fn history(&self, space: SpaceId) -> Result<Vec<LogEntry>, CardRepositoryError>;
    // Units answered as new on that day, whether or not the answer was undone.
    fn introduced(&self, space: SpaceId, day: StudyDay) -> Result<BTreeSet<UnitId>, CardRepositoryError>;
    // The most recently recorded answer not undone, among these spaces.
    fn latest_answer(&self, spaces: &[SpaceId]) -> Result<Option<LogEntry>, CardRepositoryError>;
    // Atomic. Conflict when `entry.seq` is not the next one of the unit or the card revision differs.
    fn record(&self, commit: Commit<'_>) -> Result<(), CardRepositoryError>;
    // Atomic. Replaces a derived state if the unit's history still has `seq` entries.
    fn save_state(
        &self,
        space: SpaceId,
        unit: UnitId,
        seq: u64,
        state: &CardState,
        model: &MemoryModel,
    ) -> Result<(), CardRepositoryError>;
}
