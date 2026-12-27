use std::sync::Arc;

use kernel::{NoteId, SpaceId};
use notes::NoteRepository;
use projects::{Lookup, ProjectNotes, ProjectSpaces, ProjectState};
use spaces::{SpaceKind, SpaceRepository};

pub struct SpacesProjects(pub Arc<dyn SpaceRepository>);

impl ProjectSpaces for SpacesProjects {
    fn state(&self, space: SpaceId) -> Result<ProjectState, Lookup> {
        let found = self.0.find(space).map_err(|_| Lookup::Spaces)?;
        Ok(
            found.map_or(ProjectState::Missing, |found| match (found.kind, found.archived) {
                (SpaceKind::Study, _) => ProjectState::NotProject,
                (SpaceKind::Project, false) => ProjectState::Active,
                (SpaceKind::Project, true) => ProjectState::Archived,
            }),
        )
    }
}

pub struct LiveProjectNotes(pub Arc<dyn NoteRepository>);

impl ProjectNotes for LiveProjectNotes {
    fn live(&self, space: SpaceId) -> Result<Vec<NoteId>, Lookup> {
        let notes = self.0.in_space(space).map_err(|_| Lookup::Notes)?;
        Ok(notes
            .iter()
            .filter(|note| !note.is_trashed())
            .map(|note| note.id)
            .collect())
    }
}
