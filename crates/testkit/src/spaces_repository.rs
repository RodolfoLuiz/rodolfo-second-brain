use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kernel::SpaceId;
use spaces::{Space, SpaceLink, SpaceRepository, SpaceRepositoryError};

#[derive(Debug, Default)]
struct State {
    spaces: BTreeMap<SpaceId, Space>,
    links: BTreeSet<SpaceLink>,
}

impl State {
    fn name_taken(&self, candidate: &Space) -> bool {
        !candidate.archived
            && self.spaces.values().any(|other| {
                !other.archived
                    && other.id != candidate.id
                    && other.kind == candidate.kind
                    && other.name.key() == candidate.name.key()
            })
    }
}

#[derive(Debug, Default, Clone)]
pub struct InMemorySpaces {
    state: Arc<Mutex<State>>,
}

impl InMemorySpaces {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SpaceRepository for InMemorySpaces {
    fn insert(&self, space: &Space) -> Result<(), SpaceRepositoryError> {
        let mut state = self.lock();
        if state.spaces.contains_key(&space.id) {
            return Err(SpaceRepositoryError::DuplicateId);
        }
        if state.name_taken(space) {
            return Err(SpaceRepositoryError::NameTaken);
        }
        state.spaces.insert(space.id, space.clone());
        Ok(())
    }

    fn update(&self, space: &Space) -> Result<(), SpaceRepositoryError> {
        let mut state = self.lock();
        if !state.spaces.contains_key(&space.id) {
            return Err(SpaceRepositoryError::NotFound);
        }
        if state.name_taken(space) {
            return Err(SpaceRepositoryError::NameTaken);
        }
        state.spaces.insert(space.id, space.clone());
        Ok(())
    }

    fn find(&self, id: SpaceId) -> Result<Option<Space>, SpaceRepositoryError> {
        Ok(self.lock().spaces.get(&id).cloned())
    }

    fn list(&self) -> Result<Vec<Space>, SpaceRepositoryError> {
        Ok(self.lock().spaces.values().cloned().collect())
    }

    fn add_link(&self, link: SpaceLink) -> Result<(), SpaceRepositoryError> {
        let mut state = self.lock();
        let (low, high) = link.ends();
        if !state.spaces.contains_key(&low) || !state.spaces.contains_key(&high) {
            return Err(SpaceRepositoryError::NotFound);
        }
        state.links.insert(link);
        Ok(())
    }

    fn remove_link(&self, link: SpaceLink) -> Result<(), SpaceRepositoryError> {
        self.lock().links.remove(&link);
        Ok(())
    }

    fn linked(&self, id: SpaceId) -> Result<Vec<Space>, SpaceRepositoryError> {
        let state = self.lock();
        let neighbors: BTreeSet<SpaceId> = state
            .links
            .iter()
            .filter_map(|link| match link.ends() {
                (low, high) if low == id => Some(high),
                (low, high) if high == id => Some(low),
                _ => None,
            })
            .collect();
        Ok(neighbors
            .iter()
            .filter_map(|id| state.spaces.get(id).cloned())
            .collect())
    }
}
