use cards::{Studies, StudiesError, StudyState};
use kernel::SpaceId;
use spaces::{SpaceKind, Spaces};

#[derive(Clone, Copy)]
pub struct SpaceStudies<'a>(pub Spaces<'a>);

impl Studies for SpaceStudies<'_> {
    fn state(&self, space: SpaceId) -> Result<StudyState, StudiesError> {
        let found = self.0.list().map_err(unavailable)?;
        let found = found.into_iter().find(|one| one.id == space);
        let found = found.ok_or(StudiesError::NotFound)?;
        Ok(match (found.kind, found.archived) {
            (SpaceKind::Project, _) => StudyState::NotStudy,
            (SpaceKind::Study, false) => StudyState::ActiveStudy,
            (SpaceKind::Study, true) => StudyState::ArchivedStudy,
        })
    }

    fn active_studies(&self) -> Result<Vec<SpaceId>, StudiesError> {
        let found = self.0.list().map_err(unavailable)?;
        Ok(found
            .into_iter()
            .filter(|space| space.kind == SpaceKind::Study && !space.archived)
            .map(|space| space.id)
            .collect())
    }
}

fn unavailable(error: spaces::SpaceError) -> StudiesError {
    StudiesError::Unavailable(error.to_string())
}
