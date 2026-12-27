use kernel::{ClassId, NoteId, SpaceId};
use time::OffsetDateTime;

// `event` names one occurrence, and stays the same when that occurrence is moved.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EventKey {
    pub calendar: String,
    pub event: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassNote {
    pub note: NoteId,
    pub study: SpaceId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassEvent {
    pub id: ClassId,
    pub key: EventKey,
    pub title: String,
    pub start: OffsetDateTime,
    pub end: OffsetDateTime,
    // A whole day has a date and no hour, so no time zone moves it.
    pub all_day: bool,
    pub removed: bool,
    pub chosen: Option<SpaceId>,
    pub note: Option<ClassNote>,
    // Written before the note is created, so that a retry finds it instead of making another.
    pub reserved: Option<ClassNote>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassRule {
    pub study: SpaceId,
    pub prefix: String,
}

impl ClassRule {
    pub fn matches(&self, title: &str) -> bool {
        title.trim().to_lowercase().starts_with(&self.prefix.to_lowercase())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedCalendar {
    pub id: String,
    pub cursor: Option<String>,
    // Where the complete reading that gave the cursor ended: the cursor never sees past it.
    pub until: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Assignment {
    Study(SpaceId),
    // The rules of more than one study match; the user picks.
    Conflict(Vec<SpaceId>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassView {
    pub event: ClassEvent,
    pub assignment: Assignment,
}
