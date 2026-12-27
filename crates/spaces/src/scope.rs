use std::collections::BTreeSet;

use kernel::SpaceId;

use crate::Space;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchScope {
    origin: SpaceId,
    linked: BTreeSet<SpaceId>,
}

impl SearchScope {
    pub(crate) fn new(origin: &Space, neighbors: &[Space]) -> Self {
        let visible = neighbors
            .iter()
            .filter(|space| !space.archived && space.id != origin.id);
        Self {
            origin: origin.id,
            linked: visible.map(|space| space.id).collect(),
        }
    }

    pub fn origin(&self) -> SpaceId {
        self.origin
    }

    pub fn linked(&self) -> impl Iterator<Item = SpaceId> + '_ {
        self.linked.iter().copied()
    }

    pub fn spaces(&self) -> impl Iterator<Item = SpaceId> + '_ {
        std::iter::once(self.origin).chain(self.linked())
    }

    pub fn contains(&self, id: SpaceId) -> bool {
        id == self.origin || self.linked.contains(&id)
    }
}
