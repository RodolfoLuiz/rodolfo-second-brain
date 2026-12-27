use kernel::{IdGenerator, SpaceId};

use crate::{SearchScope, Space, SpaceKind, SpaceLink, SpaceName, SpaceRepository, SpaceRepositoryError};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpaceError {
    #[error("o nome do espaço não pode ficar vazio")]
    EmptyName,
    #[error("o nome do espaço não pode ter quebras de linha nem outros caracteres de controle")]
    InvalidName,
    #[error("já existe um espaço ativo desse tipo com esse nome; escolha outro nome ou arquive o outro espaço")]
    NameTaken,
    #[error("um espaço não pode ser ligado a ele mesmo")]
    SelfLink,
    #[error("espaço não encontrado")]
    NotFound,
    #[error("o espaço está arquivado; reative-o para continuar")]
    Archived,
    #[error("{0}")]
    Repository(SpaceRepositoryError),
}

impl From<SpaceRepositoryError> for SpaceError {
    fn from(error: SpaceRepositoryError) -> Self {
        match error {
            SpaceRepositoryError::NameTaken => Self::NameTaken,
            SpaceRepositoryError::NotFound => Self::NotFound,
            other => Self::Repository(other),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Spaces<'a> {
    repository: &'a dyn SpaceRepository,
    ids: &'a dyn IdGenerator,
}

impl<'a> Spaces<'a> {
    pub fn new(repository: &'a dyn SpaceRepository, ids: &'a dyn IdGenerator) -> Self {
        Self { repository, ids }
    }

    pub fn create(&self, kind: SpaceKind, name: &str) -> Result<Space, SpaceError> {
        let space = Space {
            id: SpaceId::from(self.ids.next_id()),
            kind,
            name: SpaceName::new(name)?,
            archived: false,
        };
        self.repository.insert(&space)?;
        Ok(space)
    }

    pub fn rename(&self, id: SpaceId, name: &str) -> Result<(), SpaceError> {
        let name = SpaceName::new(name)?;
        let space = self.existing(id)?;
        Ok(self.repository.update(&Space { name, ..space })?)
    }

    pub fn archive(&self, id: SpaceId) -> Result<(), SpaceError> {
        self.set_archived(id, true)
    }

    pub fn reactivate(&self, id: SpaceId) -> Result<(), SpaceError> {
        self.set_archived(id, false)
    }

    pub fn link(&self, one: SpaceId, other: SpaceId) -> Result<(), SpaceError> {
        let link = SpaceLink::new(one, other)?;
        self.active(one)?;
        self.active(other)?;
        Ok(self.repository.add_link(link)?)
    }

    pub fn unlink(&self, one: SpaceId, other: SpaceId) -> Result<(), SpaceError> {
        Ok(self.repository.remove_link(SpaceLink::new(one, other)?)?)
    }

    pub fn list(&self) -> Result<Vec<Space>, SpaceError> {
        Ok(self.repository.list()?)
    }

    pub fn search_scope(&self, id: SpaceId) -> Result<SearchScope, SpaceError> {
        let origin = self.active(id)?;
        Ok(SearchScope::new(&origin, &self.repository.linked(id)?))
    }

    fn set_archived(&self, id: SpaceId, archived: bool) -> Result<(), SpaceError> {
        let space = self.existing(id)?;
        Ok(self.repository.update(&Space { archived, ..space })?)
    }

    fn existing(&self, id: SpaceId) -> Result<Space, SpaceError> {
        self.repository.find(id)?.ok_or(SpaceError::NotFound)
    }

    fn active(&self, id: SpaceId) -> Result<Space, SpaceError> {
        let space = self.existing(id)?;
        if space.archived {
            return Err(SpaceError::Archived);
        }
        Ok(space)
    }
}
