use kernel::{CardId, SourceRef, SpaceId};
use time::OffsetDateTime;

use crate::CardContent;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub id: CardId,
    pub space: SpaceId,
    pub content: CardContent,
    pub source: Option<SourceRef>,
    pub suspended: bool,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub deleted_at: Option<OffsetDateTime>,
    pub revision: u64,
}

impl Card {
    pub fn units(&self) -> impl Iterator<Item = UnitId> + use<> {
        let card = self.id;
        self.content.faces().into_iter().map(move |face| UnitId { card, face })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Face {
    Forward,
    Reverse,
    Cloze(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UnitId {
    pub card: CardId,
    pub face: Face,
}
