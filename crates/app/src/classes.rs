use std::sync::Arc;

use classes::{ClassNotes, ClassRepository, ClassStudies, Classes, Lookup, NoteState, Ports as ClassPorts, StudyState};
use kernel::{BlobStore, ClassId, Clock, IdGenerator, NoteId, SpaceId};
use notes::{NoteDraft, NoteRepository, Notes, Ports, SpaceReach};
use reading::{StudyClasses, StudyClassesError};
use spaces::{SpaceKind, SpaceRepository};

pub struct SpacesClasses(pub Arc<dyn SpaceRepository>);

impl ClassStudies for SpacesClasses {
    fn state(&self, space: SpaceId) -> Result<StudyState, Lookup> {
        let found = self.0.find(space).map_err(|_| Lookup::Studies)?;
        Ok(
            found.map_or(StudyState::Missing, |found| match (found.kind, found.archived) {
                (SpaceKind::Project, _) => StudyState::NotStudy,
                (SpaceKind::Study, false) => StudyState::Active,
                (SpaceKind::Study, true) => StudyState::Archived,
            }),
        )
    }
}

pub struct LiveClassNotes {
    pub repository: Arc<dyn NoteRepository>,
    pub reach: Arc<dyn SpaceReach>,
    pub blobs: Arc<dyn BlobStore>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
}

impl ClassNotes for LiveClassNotes {
    fn create(&self, id: NoteId, study: SpaceId, title: &str) -> Result<(), Lookup> {
        let notes = Notes::new(Ports {
            repository: self.repository.as_ref(),
            reach: self.reach.as_ref(),
            blobs: self.blobs.as_ref(),
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        });
        let draft = NoteDraft {
            title,
            ..NoteDraft::default()
        };
        notes
            .create_with_id(id, study, draft)
            .map(drop)
            .map_err(|_| Lookup::Notes)
    }

    fn state(&self, note: NoteId) -> Result<NoteState, Lookup> {
        let found = self.repository.find(note).map_err(|_| Lookup::Notes)?;
        Ok(found.map_or(NoteState::Gone, |found| {
            if found.is_trashed() {
                NoteState::Trashed
            } else {
                NoteState::Live
            }
        }))
    }
}

pub struct ReadingClasses {
    pub repository: Arc<dyn ClassRepository>,
    pub studies: Arc<dyn ClassStudies>,
    pub notes: Arc<dyn ClassNotes>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
}

impl ReadingClasses {
    pub fn classes(&self) -> Classes<'_> {
        Classes::new(ClassPorts {
            repository: self.repository.as_ref(),
            studies: self.studies.as_ref(),
            notes: self.notes.as_ref(),
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        })
    }
}

impl StudyClasses for ReadingClasses {
    fn holds(&self, study: SpaceId, class: ClassId) -> Result<bool, StudyClassesError> {
        let owner = self.classes().study_of(class);
        Ok(owner.map_err(|error| StudyClassesError(error.to_string()))? == Some(study))
    }
}
