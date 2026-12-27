use kernel::SpaceId;
use notes::{Reach, ReachError, SpaceReach};
use spaces::{SpaceError, Spaces};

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
