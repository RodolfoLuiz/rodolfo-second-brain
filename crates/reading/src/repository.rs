use kernel::{AnnotationId, Cfi, ClassId, Sha256, SpaceId};

use crate::{Annotation, Book, ShelfBook, StudyBook};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BookRepositoryError {
    #[error("já existe um registro com esse identificador")]
    DuplicateId,
    #[error("registro não encontrado")]
    NotFound,
    #[error("a marcação foi alterada por outra gravação")]
    Conflict,
    #[error("falha ao acessar os livros: {0}")]
    Storage(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    Removed,
    KeptForNote,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Marks {
    pub total: usize,
    pub notes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookRemoval {
    Removed,
    Changed(Marks),
}

pub trait BookRepository: Send + Sync {
    // Atomic and idempotent: rows already stored win over the given ones.
    fn add(&self, book: &Book, study: &StudyBook) -> Result<ShelfBook, BookRepositoryError>;
    fn find(&self, space: SpaceId, book: Sha256) -> Result<Option<ShelfBook>, BookRepositoryError>;
    // Oldest first, then by hash.
    fn shelf(&self, space: SpaceId) -> Result<Vec<ShelfBook>, BookRepositoryError>;
    fn set_position(&self, space: SpaceId, book: Sha256, position: &Cfi) -> Result<(), BookRepositoryError>;
    // The annotation and its class are written together or not at all.
    fn insert_annotation(&self, annotation: &Annotation) -> Result<(), BookRepositoryError>;
    // Only the mark, the note, the update time and the revision may change.
    fn update_annotation(&self, annotation: &Annotation, expected: u64) -> Result<(), BookRepositoryError>;
    fn annotation(&self, space: SpaceId, id: AnnotationId) -> Result<Option<Annotation>, BookRepositoryError>;
    // Oldest first, then by identifier.
    fn annotations(&self, space: SpaceId, book: Sha256) -> Result<Vec<Annotation>, BookRepositoryError>;
    fn remove_annotation(
        &self,
        space: SpaceId,
        id: AnnotationId,
        with_note: bool,
    ) -> Result<Removal, BookRepositoryError>;
    // Leaves the annotation itself untouched, revision included.
    fn assign(&self, space: SpaceId, id: AnnotationId, class: Option<ClassId>) -> Result<(), BookRepositoryError>;
    // Oldest first, then by identifier.
    fn class_annotations(&self, space: SpaceId, class: ClassId) -> Result<Vec<Annotation>, BookRepositoryError>;
    fn last_book(&self, space: SpaceId, class: ClassId) -> Result<Option<Sha256>, BookRepositoryError>;
    fn set_last_book(&self, space: SpaceId, class: ClassId, book: Sha256) -> Result<(), BookRepositoryError>;
    // Counts and removes in one transaction; the shared book and its file stay.
    fn remove_book(&self, space: SpaceId, book: Sha256, expected: Marks) -> Result<BookRemoval, BookRepositoryError>;
}
