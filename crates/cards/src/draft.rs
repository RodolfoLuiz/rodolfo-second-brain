use std::fmt;

use kernel::{CardId, DraftId, Sha256, SourceRef, SpaceId, SyncItemId, SyncRunId};
use time::OffsetDateTime;

use crate::CardContent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftState {
    Proposed,
    Edited,
    Approved,
    Discarded,
}

impl DraftState {
    pub fn is_pending(self) -> bool {
        matches!(self, Self::Proposed | Self::Edited)
    }
}

// The attempt fences out a worker whose lease was taken over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    pub run: SyncRunId,
    pub item: SyncItemId,
    pub attempt: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("o rascunho já foi aprovado ou descartado")]
pub struct Decided;

#[derive(Clone, PartialEq, Eq)]
pub struct DraftRecord {
    pub id: DraftId,
    pub space: SpaceId,
    pub state: DraftState,
    pub proposed: CardContent,
    pub content: CardContent,
    pub source: SourceRef,
    pub excerpt: Option<Sha256>,
    pub ticket: Option<Ticket>,
    pub card: Option<CardId>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub revision: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub struct CardDraft {
    record: DraftRecord,
}

impl fmt::Debug for CardDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let record = &self.record;
        write!(f, "CardDraft({}, {:?})", record.id, record.state)
    }
}

impl CardDraft {
    pub fn restore(record: DraftRecord) -> Self {
        Self { record }
    }

    pub fn record(&self) -> &DraftRecord {
        &self.record
    }

    pub fn id(&self) -> DraftId {
        self.record.id
    }

    pub fn space(&self) -> SpaceId {
        self.record.space
    }

    pub fn state(&self) -> DraftState {
        self.record.state
    }

    pub fn content(&self) -> &CardContent {
        &self.record.content
    }

    pub fn source(&self) -> &SourceRef {
        &self.record.source
    }

    pub fn revision(&self) -> u64 {
        self.record.revision
    }

    pub fn edit(&mut self, content: CardContent, at: OffsetDateTime) -> Result<(), Decided> {
        self.turn(DraftState::Edited, at)?;
        self.record.content = content;
        Ok(())
    }

    pub(crate) fn approve(&mut self, card: CardId, at: OffsetDateTime) -> Result<(), Decided> {
        self.turn(DraftState::Approved, at)?;
        self.record.card = Some(card);
        Ok(())
    }

    pub fn discard(&mut self, at: OffsetDateTime) -> Result<(), Decided> {
        self.turn(DraftState::Discarded, at)
    }

    fn turn(&mut self, state: DraftState, at: OffsetDateTime) -> Result<(), Decided> {
        if !self.record.state.is_pending() {
            return Err(Decided);
        }
        self.record.state = state;
        self.record.updated_at = at;
        self.record.revision = self.record.revision.saturating_add(1);
        Ok(())
    }
}
