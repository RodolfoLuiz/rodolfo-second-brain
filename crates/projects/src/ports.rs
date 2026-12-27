use std::path::{Path, PathBuf};

use kernel::{NoteId, RepoId, SpaceId};

use crate::{Location, Placement, RepoLink};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProjectRepositoryError {
    #[error("já existe um registro com esse identificador")]
    DuplicateId,
    #[error("registro não encontrado")]
    NotFound,
    #[error("falha ao acessar os projetos: {0}")]
    Storage(String),
}

pub trait ProjectRepository: Send + Sync {
    fn placement(&self, note: NoteId) -> Result<Option<Placement>, ProjectRepositoryError>;
    fn placements(&self, space: SpaceId) -> Result<Vec<Placement>, ProjectRepositoryError>;
    // All of them are written, or none.
    fn save_placements(&self, placements: &[Placement]) -> Result<(), ProjectRepositoryError>;
    fn insert_repo(&self, link: &RepoLink) -> Result<(), ProjectRepositoryError>;
    fn repo(&self, id: RepoId) -> Result<Option<RepoLink>, ProjectRepositoryError>;
    // Oldest first.
    fn repos(&self, space: SpaceId) -> Result<Vec<RepoLink>, ProjectRepositoryError>;
    fn all_repos(&self) -> Result<Vec<RepoLink>, ProjectRepositoryError>;
    fn delete_repo(&self, id: RepoId) -> Result<(), ProjectRepositoryError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectState {
    Active,
    Archived,
    NotProject,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Lookup {
    #[error("falha ao consultar o projeto")]
    Spaces,
    #[error("falha ao consultar as notas")]
    Notes,
}

pub trait ProjectSpaces: Send + Sync {
    fn state(&self, space: SpaceId) -> Result<ProjectState, Lookup>;
}

pub trait ProjectNotes: Send + Sync {
    // The notes of the space outside the trash, in the order the screens list them.
    fn live(&self, space: SpaceId) -> Result<Vec<NoteId>, Lookup>;
}

// Only reads: a linked repository is never changed.
pub trait RepoLocator: Send + Sync {
    fn exists(&self, folder: &Path) -> bool;
    // The form in which two spellings of one folder are equal.
    fn canonical(&self, folder: &Path) -> Option<PathBuf>;
    fn locate(&self, folder: &Path) -> Option<Location>;
}
