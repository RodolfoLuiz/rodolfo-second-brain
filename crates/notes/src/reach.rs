use std::collections::BTreeSet;

use kernel::SpaceId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reach {
    origin: SpaceId,
    active: bool,
    linked: BTreeSet<SpaceId>,
}

impl Reach {
    pub fn active(origin: SpaceId, linked: impl IntoIterator<Item = SpaceId>) -> Self {
        Self {
            origin,
            active: true,
            linked: linked.into_iter().filter(|space| *space != origin).collect(),
        }
    }

    pub fn archived(origin: SpaceId) -> Self {
        Self {
            origin,
            active: false,
            linked: BTreeSet::new(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn contains(&self, space: SpaceId) -> bool {
        space == self.origin || self.linked.contains(&space)
    }

    pub fn spaces(&self) -> Vec<SpaceId> {
        std::iter::once(self.origin)
            .chain(self.linked.iter().copied())
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReachError {
    #[error("espaço não encontrado")]
    NotFound,
    #[error("falha ao consultar as ligações entre espaços: {0}")]
    Unavailable(String),
}

pub trait SpaceReach: Send + Sync {
    fn reach(&self, space: SpaceId) -> Result<Reach, ReachError>;
}
