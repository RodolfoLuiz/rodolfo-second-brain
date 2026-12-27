use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use kernel::{NoteId, RepoId, SpaceId};
use projects::{Placement, ProjectRepository, ProjectRepositoryError, RepoLink};

#[derive(Default)]
struct State {
    placements: BTreeMap<NoteId, Placement>,
    repos: BTreeMap<RepoId, RepoLink>,
}

#[derive(Default)]
pub struct InMemoryProjects {
    state: Mutex<State>,
}

impl InMemoryProjects {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ProjectRepository for InMemoryProjects {
    fn placement(&self, note: NoteId) -> Result<Option<Placement>, ProjectRepositoryError> {
        Ok(self.lock().placements.get(&note).copied())
    }

    fn placements(&self, space: SpaceId) -> Result<Vec<Placement>, ProjectRepositoryError> {
        let state = self.lock();
        let found = state.placements.values().filter(|placement| placement.space == space);
        Ok(found.copied().collect())
    }

    fn save_placements(&self, placements: &[Placement]) -> Result<(), ProjectRepositoryError> {
        let mut state = self.lock();
        for placement in placements {
            state.placements.insert(placement.note, *placement);
        }
        Ok(())
    }

    fn insert_repo(&self, link: &RepoLink) -> Result<(), ProjectRepositoryError> {
        let mut state = self.lock();
        if state.repos.contains_key(&link.id) {
            return Err(ProjectRepositoryError::DuplicateId);
        }
        state.repos.insert(link.id, link.clone());
        Ok(())
    }

    fn repo(&self, id: RepoId) -> Result<Option<RepoLink>, ProjectRepositoryError> {
        Ok(self.lock().repos.get(&id).cloned())
    }

    fn repos(&self, space: SpaceId) -> Result<Vec<RepoLink>, ProjectRepositoryError> {
        let state = self.lock();
        Ok(state
            .repos
            .values()
            .filter(|link| link.space == space)
            .cloned()
            .collect())
    }

    fn all_repos(&self) -> Result<Vec<RepoLink>, ProjectRepositoryError> {
        Ok(self.lock().repos.values().cloned().collect())
    }

    fn delete_repo(&self, id: RepoId) -> Result<(), ProjectRepositoryError> {
        let removed = self.lock().repos.remove(&id);
        removed.map(drop).ok_or(ProjectRepositoryError::NotFound)
    }
}
