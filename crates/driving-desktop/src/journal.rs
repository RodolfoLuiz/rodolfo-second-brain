use cards::{CardError, CardRepositoryError};
use classes::{CalendarError, ClassError};
use kernel::{CardId, NoteId, SpaceId};
use notes::{NoteError, NoteRepositoryError};
use projects::{ProjectError, ProjectRepositoryError};
use reading::{BookRepositoryError, ReadingError};
use spaces::SpaceError;
use sync::SyncError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    App,
    Note(NoteId),
    Space(SpaceId),
    Card(CardId),
}

// Only fixed words and identifiers reach the log: error messages may quote what the user wrote.
pub trait Journal: Send + Sync {
    fn record(&self, operation: &'static str, subject: Subject, outcome: &'static str);
}

pub fn project_code(error: &ProjectError) -> &'static str {
    match error {
        ProjectError::NotFound => "not_found",
        ProjectError::NotAProject => "not_a_project",
        ProjectError::Archived => "space_archived",
        ProjectError::NoteNotFound => "note_not_found",
        ProjectError::EmptyLink => "empty_link",
        ProjectError::RelativeFolder => "relative_folder",
        ProjectError::InvalidRemote => "invalid_remote",
        ProjectError::CredentialInRemote => "credential_in_remote",
        ProjectError::AlreadyLinked => "already_linked",
        ProjectError::LinkNotFound => "link_not_found",
        ProjectError::Lookup(_) => "lookup",
        ProjectError::Repository(ProjectRepositoryError::Storage(_)) => "storage",
        ProjectError::Repository(_) => "repository",
    }
}

pub fn class_code(error: &ClassError) -> &'static str {
    match error {
        ClassError::NotFound => "not_found",
        ClassError::StudyNotFound => "space_not_found",
        ClassError::NotAStudy => "not_a_study",
        ClassError::Archived => "space_archived",
        ClassError::EmptyRule => "empty_rule",
        ClassError::RepeatedRule => "repeated_rule",
        ClassError::Unmatched => "unmatched",
        ClassError::ChooseStudy(_) => "choose_study",
        ClassError::NoteTrashed => "note_trashed",
        ClassError::Calendar(CalendarError::Unavailable) => "unavailable",
        ClassError::Calendar(CalendarError::ReconnectRequired) => "reconnect",
        ClassError::Calendar(_) => "calendar",
        ClassError::Lookup(_) => "lookup",
        ClassError::Repository(_) => "repository",
    }
}

pub fn note_code(error: &NoteError) -> &'static str {
    match error {
        NoteError::EmptyTitle => "empty_title",
        NoteError::InvalidTitle => "invalid_title",
        NoteError::InvalidTag => "invalid_tag",
        NoteError::NotFound => "not_found",
        NoteError::SpaceNotFound => "space_not_found",
        NoteError::SpaceArchived => "space_archived",
        NoteError::Conflict => "conflict",
        NoteError::NotEditableByTool => "not_editable",
        NoteError::Expired => "expired",
        NoteError::UnsupportedImage => "unsupported_image",
        NoteError::ImageTooLarge => "image_too_large",
        NoteError::ImageNotFound => "image_not_found",
        NoteError::TemplateNotFound => "template_not_found",
        NoteError::TemplateNameTaken => "template_name_taken",
        NoteError::Repository(NoteRepositoryError::Storage(_)) => "storage",
        NoteError::Repository(_) => "repository",
        NoteError::Reach(_) => "reach",
        NoteError::Blob(_) => "blob",
        NoteError::Export(_) => "export",
    }
}

pub fn reading_code(error: &ReadingError) -> &'static str {
    match error {
        ReadingError::SpaceNotFound => "space_not_found",
        ReadingError::MarksChanged(_) => "marks_changed",
        ReadingError::SpaceArchived => "space_archived",
        ReadingError::NotAStudy => "not_a_study",
        ReadingError::BookNotFound => "book_not_found",
        ReadingError::AnnotationNotFound => "annotation_not_found",
        ReadingError::ClassNotFound => "class_not_found",
        ReadingError::Classes(_) => "classes",
        ReadingError::NoteWouldBeLost => "note_would_be_lost",
        ReadingError::EmptyQuote => "empty_quote",
        ReadingError::QuoteTooLong => "quote_too_long",
        ReadingError::Conflict => "conflict",
        ReadingError::Epub(_) => "epub",
        ReadingError::Repository(BookRepositoryError::Storage(_)) => "storage",
        ReadingError::Repository(_) => "repository",
        ReadingError::Studies(_) => "studies",
        ReadingError::Blob(_) => "blob",
    }
}

pub fn card_code(error: &CardError) -> &'static str {
    match error {
        CardError::SpaceNotFound => "space_not_found",
        CardError::SpaceArchived => "space_archived",
        CardError::NotAStudy => "not_a_study",
        CardError::CardNotFound => "card_not_found",
        CardError::Suspended => "suspended",
        CardError::NotDue => "not_due",
        CardError::PresentationExpired => "expired",
        CardError::Conflict => "conflict",
        CardError::NothingToUndo => "nothing_to_undo",
        CardError::UndoTooOld => "undo_too_old",
        CardError::EmptyFront | CardError::EmptyBack | CardError::NoCloze | CardError::InvalidCloze => "content",
        CardError::RetentionTooHigh | CardError::RetentionTooLow => "retention",
        CardError::StepTooLong | CardError::StepTooShort => "step",
        CardError::DraftNotFound => "draft_not_found",
        CardError::DraftDecided => "draft_decided",
        CardError::Rejected(_) => "rejected",
        CardError::Drafts(_) => "drafts",
        CardError::Origins(_) => "origins",
        CardError::Scheduler(_) => "scheduler",
        CardError::Repository(CardRepositoryError::Storage(_)) => "storage",
        CardError::Repository(_) => "repository",
        CardError::Studies(_) => "studies",
    }
}

pub fn sync_code(error: &SyncError) -> &'static str {
    match error {
        SyncError::Cards(error) => card_code(error),
        SyncError::Queue(_) => "queue",
        SyncError::Config(_) => "config",
        SyncError::ConsentNeeded(_) => "consent_needed",
        SyncError::OtherSpace => "other_space",
        SyncError::Library(_) => "library",
        SyncError::Brain(_) => "brain",
        SyncError::Settings(_) => "settings",
    }
}

pub fn space_code(error: &SpaceError) -> &'static str {
    match error {
        SpaceError::EmptyName => "empty_name",
        SpaceError::InvalidName => "invalid_name",
        SpaceError::NameTaken => "name_taken",
        SpaceError::SelfLink => "self_link",
        SpaceError::NotFound => "not_found",
        SpaceError::Archived => "archived",
        SpaceError::Repository(_) => "storage",
    }
}
