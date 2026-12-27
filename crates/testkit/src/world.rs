use kernel::SpaceId;
use notes::{Reach, ReachError, SpaceReach};
use reading::{SpaceState, StudySpaces, StudySpacesError};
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
