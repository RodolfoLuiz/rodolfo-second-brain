use kernel::{NoteId, Sha256, SpaceId};
use time::OffsetDateTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Category {
    Todo,
    Done,
    Architecture,
    Pending,
    #[default]
    General,
}

impl Category {
    pub const ALL: [Self; 5] = [Self::Todo, Self::Done, Self::Architecture, Self::Pending, Self::General];

    pub fn name(self) -> &'static str {
        match self {
            Self::Todo => "A fazer",
            Self::Done => "Feito",
            Self::Architecture => "Arquitetura",
            Self::Pending => "Pendências",
            Self::General => "Geral",
        }
    }
}

// The fingerprint is of what went into the brain, computed by whoever wrote it there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recorded {
    pub fingerprint: Sha256,
    pub at: OffsetDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub note: NoteId,
    pub space: SpaceId,
    pub category: Category,
    pub done_at: Option<OffsetDateTime>,
    pub recorded: Option<Recorded>,
}

impl Placement {
    pub fn new(space: SpaceId, note: NoteId) -> Self {
        Self {
            note,
            space,
            category: Category::General,
            done_at: None,
            recorded: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub note: NoteId,
    pub done_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub category: Category,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrainState {
    NotRecorded,
    UpToDate,
    Changed,
    // Still in the brain although the note left the project's live notes.
    Removed,
}
