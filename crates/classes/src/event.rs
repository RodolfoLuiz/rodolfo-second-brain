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
    // The study of the book marks tied to the class; repositories read it and never save it.
    pub marked: Option<SpaceId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassRule {
    pub study: SpaceId,
    pub prefix: String,
}

impl ClassRule {
    pub fn matches(&self, title: &str) -> bool {
        let (title, prefix) = (title.trim().to_lowercase(), self.prefix.to_lowercase());
        // Titles often open with an emoji, which a rule written in letters leaves out.
        let words = title.trim_start_matches(|letter: char| !letter.is_alphanumeric());
        title.starts_with(&prefix) || words.starts_with(&prefix)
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
