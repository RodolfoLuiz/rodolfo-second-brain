use std::sync::Arc;

use kernel::SpaceId;
use notes::{Reach, ReachError, SpaceReach};
use reading::{SpaceState, StudySpaces, StudySpacesError};
use spaces::{SpaceError, SpaceKind, SpaceRepository, Spaces};

#[derive(Clone, Copy)]
pub struct SpacesReach<'a>(pub Spaces<'a>);

impl SpaceReach for SpacesReach<'_> {
    fn reach(&self, space: SpaceId) -> Result<Reach, ReachError> {
        match self.0.search_scope(space) {
            Ok(scope) => Ok(Reach::active(space, scope.linked())),
            Err(SpaceError::Archived) => Ok(Reach::archived(space)),
            Err(SpaceError::NotFound) => Err(ReachError::NotFound),
            Err(error) => Err(ReachError::Unavailable(error.to_string())),
        }
    }
}

pub struct ReadingStudies(pub Arc<dyn SpaceRepository>);

impl StudySpaces for ReadingStudies {
    fn state(&self, space: SpaceId) -> Result<SpaceState, StudySpacesError> {
        match self.0.find(space) {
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
