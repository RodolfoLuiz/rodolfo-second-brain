use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use cards::{Studies, StudiesError, StudyState};
use kernel::{ClassId, SpaceId};
use notes::{Reach, ReachError, SpaceReach};
use reading::{SpaceState, StudyClasses, StudyClassesError, StudySpaces, StudySpacesError};
use spaces::{SpaceError, SpaceKind, SpaceRepository, Spaces};

use crate::{InMemorySpaces, SequentialIds};

#[derive(Debug, Default)]
pub struct FakeSpaces {
    repository: InMemorySpaces,
    ids: SequentialIds,
}

impl FakeSpaces {
    fn spaces(&self) -> Spaces<'_> {
        Spaces::new(&self.repository, &self.ids)
    }

    pub fn study(&self, name: &str) -> SpaceId {
        self.create(SpaceKind::Study, name)
    }

    pub fn project(&self, name: &str) -> SpaceId {
        self.create(SpaceKind::Project, name)
    }

    fn create(&self, kind: SpaceKind, name: &str) -> SpaceId {
        match self.spaces().create(kind, name) {
            Ok(space) => space.id,
            Err(error) => panic!("space {name}: {error}"),
        }
    }

    pub fn link(&self, one: SpaceId, other: SpaceId) {
        expect(self.spaces().link(one, other));
    }

    pub fn unlink(&self, one: SpaceId, other: SpaceId) {
        expect(self.spaces().unlink(one, other));
    }

    pub fn archive(&self, space: SpaceId) {
        expect(self.spaces().archive(space));
    }

    pub fn reactivate(&self, space: SpaceId) {
        expect(self.spaces().reactivate(space));
    }
}

fn expect(outcome: Result<(), SpaceError>) {
    if let Err(error) = outcome {
        panic!("space operation: {error}");
    }
}

impl SpaceReach for FakeSpaces {
    fn reach(&self, space: SpaceId) -> Result<Reach, ReachError> {
        match self.spaces().search_scope(space) {
            Ok(scope) => Ok(Reach::active(space, scope.linked())),
            Err(SpaceError::Archived) => Ok(Reach::archived(space)),
            Err(SpaceError::NotFound) => Err(ReachError::NotFound),
            Err(error) => Err(ReachError::Unavailable(error.to_string())),
        }
    }
}

impl StudySpaces for FakeSpaces {
    fn state(&self, space: SpaceId) -> Result<SpaceState, StudySpacesError> {
        match self.repository.find(space) {
            Ok(Some(found)) => Ok(match (found.kind, found.archived) {
                (SpaceKind::Project, _) => SpaceState::NotStudy,
                (SpaceKind::Study, false) => SpaceState::ActiveStudy,
                (SpaceKind::Study, true) => SpaceState::ArchivedStudy,
            }),
            Ok(None) => Err(StudySpacesError::NotFound),
            Err(error) => Err(StudySpacesError::Unavailable(error.to_string())),
        }
    }
}

impl Studies for FakeSpaces {
    fn state(&self, space: SpaceId) -> Result<StudyState, StudiesError> {
        match StudySpaces::state(self, space) {
            Ok(SpaceState::ActiveStudy) => Ok(StudyState::ActiveStudy),
            Ok(SpaceState::ArchivedStudy) => Ok(StudyState::ArchivedStudy),
            Ok(SpaceState::NotStudy) => Ok(StudyState::NotStudy),
            Err(StudySpacesError::NotFound) => Err(StudiesError::NotFound),
            Err(StudySpacesError::Unavailable(cause)) => Err(StudiesError::Unavailable(cause)),
        }
    }

    fn active_studies(&self) -> Result<Vec<SpaceId>, StudiesError> {
        let spaces = self.repository.list();
        let spaces = spaces.map_err(|error| StudiesError::Unavailable(error.to_string()))?;
        Ok(spaces
            .into_iter()
            .filter(|space| space.kind == SpaceKind::Study && !space.archived)
            .map(|space| space.id)
            .collect())
    }
}

#[derive(Debug, Default)]
pub struct FakeClasses {
    held: Mutex<BTreeMap<ClassId, SpaceId>>,
}

impl FakeClasses {
    pub fn teach(&self, study: SpaceId, class: ClassId) {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(class, study);
    }
}

impl StudyClasses for FakeClasses {
    fn holds(&self, study: SpaceId, class: ClassId) -> Result<bool, StudyClassesError> {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(held.get(&class) == Some(&study))
    }
}
