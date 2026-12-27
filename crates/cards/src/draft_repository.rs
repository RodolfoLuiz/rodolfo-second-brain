use kernel::{DraftId, Sha256, SourceRef, SpaceId};

use crate::{Card, CardDraft};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DraftRepositoryError {
    #[error("já existe um registro com esse identificador")]
    DuplicateId,
    #[error("rascunho não encontrado")]
    NotFound,
    #[error("o rascunho foi alterado por outra gravação")]
    Conflict,
    #[error("a tarefa que gerava esses rascunhos não está mais em andamento")]
    StaleTicket,
    #[error("falha ao acessar os rascunhos: {0}")]
    Storage(String),
}

#[derive(Debug, Default)]
pub struct Shelf {
    pub cards: Vec<Card>,
    pub drafts: Vec<CardDraft>,
}

pub trait DraftInbox: Send + Sync {
    fn shelf(&self, space: SpaceId) -> Result<Shelf, DraftRepositoryError>;
    // Atomic: `decide` sees the shelf of the same transaction that stores the new drafts it returns.
    fn add(&self, space: SpaceId, decide: &mut dyn FnMut(&Shelf) -> Vec<CardDraft>)
    -> Result<(), DraftRepositoryError>;
}

// Drafts of an unfinished task are staged: `find` and `drafts` do not return them.
pub trait DraftRepository: DraftInbox {
    fn find(&self, space: SpaceId, id: DraftId) -> Result<Option<CardDraft>, DraftRepositoryError>;
    fn drafts(&self, space: SpaceId) -> Result<Vec<CardDraft>, DraftRepositoryError>;
    fn save(&self, draft: &CardDraft, expected: u64) -> Result<(), DraftRepositoryError>;
    fn approve(&self, draft: &CardDraft, expected: u64, card: &Card) -> Result<(), DraftRepositoryError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("falha ao conferir a origem: {0}")]
pub struct OriginsError(pub String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("falha ao conferir a imagem: {0}")]
pub struct CardImagesError(pub String);

// Answers only for images held by the cards and pending drafts of that one space.
pub trait CardImages: Send + Sync {
    fn holds_image(&self, space: SpaceId, hash: Sha256) -> Result<bool, CardImagesError>;
}

pub trait Origins: Send + Sync {
    fn holds(&self, space: SpaceId, source: &SourceRef) -> Result<bool, OriginsError>;
}
