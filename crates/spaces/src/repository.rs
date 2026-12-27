use kernel::SpaceId;

use crate::{Space, SpaceLink};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpaceRepositoryError {
    #[error("já existe um espaço ativo desse tipo com esse nome")]
    NameTaken,
    #[error("já existe um espaço com esse identificador")]
    DuplicateId,
    #[error("espaço não encontrado")]
    NotFound,
    #[error("falha ao acessar os espaços: {0}")]
    Storage(String),
}

pub trait SpaceRepository: Send + Sync {
    fn insert(&self, space: &Space) -> Result<(), SpaceRepositoryError>;
    fn update(&self, space: &Space) -> Result<(), SpaceRepositoryError>;
    fn find(&self, id: SpaceId) -> Result<Option<Space>, SpaceRepositoryError>;
    fn list(&self) -> Result<Vec<Space>, SpaceRepositoryError>;
    fn add_link(&self, link: SpaceLink) -> Result<(), SpaceRepositoryError>;
    fn remove_link(&self, link: SpaceLink) -> Result<(), SpaceRepositoryError>;
    fn linked(&self, id: SpaceId) -> Result<Vec<Space>, SpaceRepositoryError>;
}
