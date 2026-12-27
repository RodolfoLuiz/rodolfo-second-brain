use kernel::{NoteId, Sha256, SpaceId, TemplateId};
use time::OffsetDateTime;

use crate::{Attachment, LinkTarget, Note, NoteSummary, NoteTemplate, StoredLink, Title};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NoteRepositoryError {
    #[error("já existe um registro com esse identificador")]
    DuplicateId,
    #[error("registro não encontrado")]
    NotFound,
    #[error("a nota foi alterada por outra gravação")]
    Conflict,
    #[error("já existe um modelo com esse nome no espaço")]
    NameTaken,
    #[error("falha ao acessar as notas: {0}")]
    Storage(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub source: NoteId,
    pub title: Title,
    pub target: LinkTarget,
}

#[derive(Debug, Clone, Copy)]
pub struct NoteChange<'a> {
    pub note: &'a Note,
    // An absent target never erases a binding, and unchanged rows are not rewritten.
    pub links: &'a [StoredLink],
    pub bindings: &'a [Binding],
    pub attachments: &'a [Attachment],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Citation {
    pub source: NoteSummary,
    pub trashed: bool,
    pub link: StoredLink,
}

pub trait NoteRepository: Send + Sync {
    fn insert(&self, change: NoteChange<'_>) -> Result<(), NoteRepositoryError>;
    fn update(&self, change: NoteChange<'_>, expected: u64) -> Result<(), NoteRepositoryError>;
    fn find(&self, id: NoteId) -> Result<Option<Note>, NoteRepositoryError>;
    fn in_space(&self, space: SpaceId) -> Result<Vec<Note>, NoteRepositoryError>;
    fn links(&self, id: NoteId) -> Result<Vec<StoredLink>, NoteRepositoryError>;
    // Outside the trash, oldest identifier first: homonym resolution depends on it.
    fn titled(&self, spaces: &[SpaceId], key: &str) -> Result<Vec<NoteSummary>, NoteRepositoryError>;
    fn citations(&self, spaces: &[SpaceId], target: NoteId, key: &str) -> Result<Vec<Citation>, NoteRepositoryError>;
    fn trashed_until(&self, cutoff: OffsetDateTime) -> Result<Vec<NoteSummary>, NoteRepositoryError>;
    fn purge(&self, id: NoteId, cutoff: OffsetDateTime) -> Result<bool, NoteRepositoryError>;
    fn add_attachment(&self, attachment: &Attachment) -> Result<Attachment, NoteRepositoryError>;
    fn attachments(&self, note: NoteId) -> Result<Vec<Attachment>, NoteRepositoryError>;
    fn attachment_in_space(&self, space: SpaceId, hash: Sha256) -> Result<Option<Attachment>, NoteRepositoryError>;
    fn insert_template(&self, template: &NoteTemplate) -> Result<(), NoteRepositoryError>;
    fn templates(&self, space: SpaceId) -> Result<Vec<NoteTemplate>, NoteRepositoryError>;
    fn delete_template(&self, space: SpaceId, id: TemplateId) -> Result<(), NoteRepositoryError>;
}
