use kernel::{ClassId, NoteId, SpaceId};
use time::OffsetDateTime;

use crate::{ClassEvent, ClassRule, SelectedCalendar};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Calendar {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub from: OffsetDateTime,
    pub until: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    pub event: String,
    pub title: String,
    pub start: OffsetDateTime,
    pub end: OffsetDateTime,
    pub all_day: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Delta {
    pub changed: Vec<Occurrence>,
    pub removed: Vec<String>,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CalendarError {
    #[error("não foi possível falar com a agenda agora")]
    Unavailable,
    #[error("a autorização da agenda expirou; reconecte a conta")]
    ReconnectRequired,
    #[error("a agenda pede uma nova leitura completa")]
    CursorExpired,
    #[error("a agenda respondeu com um erro")]
    Failed,
}

// Reading is all there is: no method can change the calendar.
pub trait CalendarSource: Send + Sync {
    fn calendars(&self) -> Result<Vec<Calendar>, CalendarError>;
    // Without a cursor, everything in the window; with one, what changed since it was given.
    fn changes(&self, calendar: &str, window: Window, cursor: Option<&str>) -> Result<Delta, CalendarError>;
    // One occurrence wherever it is now; `None` when it was deleted or cancelled.
    fn event(&self, calendar: &str, event: &str) -> Result<Option<Occurrence>, CalendarError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClassRepositoryError {
    #[error("falha ao acessar as aulas: {0}")]
    Storage(String),
}

pub trait ClassRepository: Send + Sync {
    fn rules(&self) -> Result<Vec<ClassRule>, ClassRepositoryError>;
    fn replace_rules(&self, rules: &[ClassRule]) -> Result<(), ClassRepositoryError>;
    fn calendars(&self) -> Result<Vec<SelectedCalendar>, ClassRepositoryError>;
    fn replace_calendars(&self, calendars: &[SelectedCalendar]) -> Result<(), ClassRepositoryError>;
    fn event(&self, id: ClassId) -> Result<Option<ClassEvent>, ClassRepositoryError>;
    fn events(&self) -> Result<Vec<ClassEvent>, ClassRepositoryError>;
    // Saves by identifier and deletes in one transaction, with the cursor of the calendar when one is given.
    fn apply(
        &self,
        saved: &[ClassEvent],
        deleted: &[ClassId],
        cursor: Option<&SelectedCalendar>,
    ) -> Result<(), ClassRepositoryError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudyState {
    Active,
    Archived,
    NotStudy,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteState {
    Live,
    Trashed,
    Gone,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Lookup {
    #[error("falha ao consultar o estudo")]
    Studies,
    #[error("falha ao acessar a nota")]
    Notes,
}

pub trait ClassStudies: Send + Sync {
    fn state(&self, space: SpaceId) -> Result<StudyState, Lookup>;
}

pub trait ClassNotes: Send + Sync {
    fn create(&self, id: NoteId, study: SpaceId, title: &str) -> Result<(), Lookup>;
    fn state(&self, note: NoteId) -> Result<NoteState, Lookup>;
}
