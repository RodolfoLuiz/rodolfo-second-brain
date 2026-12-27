use std::path::{Path, PathBuf};
use std::sync::Arc;

use brain::{GraphRepository, QuestionSet};
use cards::{CardRepository, Cards, Scheduler, Studies};
use classes::{ClassNotes, ClassRepository, ClassStudies, Classes};
use kernel::{BlobStore, Clock, IdGenerator, SettingStore, Sha256, SpaceId};
use notes::{ExportTarget, ImageType, NoteRepository, Notes, Ports, SpaceReach};
use projects::{ProjectNotes, ProjectRepository, ProjectSpaces, Projects, RepoLocator};
use spaces::{SpaceRepository, Spaces};

use crate::assistant::Assistant;
use crate::backup_host::BackupHost;
use crate::calendar_host::CalendarHost;
use crate::journal::Journal;
use crate::library::Library;
use crate::model_host::ModelHost;
use crate::tuning_host::TuningCenter;

pub struct ProjectParts {
    pub repository: Arc<dyn ProjectRepository>,
    pub spaces: Arc<dyn ProjectSpaces>,
    pub notes: Arc<dyn ProjectNotes>,
    pub locator: Arc<dyn RepoLocator>,
    pub open_folder: fn(&Path) -> std::io::Result<()>,
}

pub struct ClassParts {
    pub repository: Arc<dyn ClassRepository>,
    pub studies: Arc<dyn ClassStudies>,
    pub notes: Arc<dyn ClassNotes>,
    pub calendar: Arc<dyn CalendarHost>,
}

pub struct Services {
    pub classes: ClassParts,
    pub projects: ProjectParts,
    pub spaces: Arc<dyn SpaceRepository>,
    pub graph: Arc<dyn GraphRepository>,
    pub questions: Arc<dyn QuestionSet>,
    pub notes: Arc<dyn NoteRepository>,
    pub reach: Arc<dyn SpaceReach>,
    pub blobs: Arc<dyn BlobStore>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
    pub settings: Arc<dyn SettingStore>,
    pub export_target: fn(PathBuf) -> Box<dyn ExportTarget>,
    pub journal: Arc<dyn Journal>,
    pub library: Library,
    pub cards: Arc<dyn CardRepository>,
    pub studies: Arc<dyn Studies>,
    pub scheduler: Arc<dyn Scheduler>,
    pub backup: Arc<dyn BackupHost>,
    pub assistant: Assistant,
    pub card_images: Arc<dyn cards::CardImages>,
    pub model: Arc<dyn ModelHost>,
    pub tuning: TuningCenter,
}

impl Services {
    pub fn spaces(&self) -> Spaces<'_> {
        Spaces::new(self.spaces.as_ref(), self.ids.as_ref())
    }

    pub fn projects(&self) -> Projects<'_> {
        Projects::new(projects::Ports {
            repository: self.projects.repository.as_ref(),
            spaces: self.projects.spaces.as_ref(),
            notes: self.projects.notes.as_ref(),
            locator: self.projects.locator.as_ref(),
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        })
    }

    pub fn classes(&self) -> Classes<'_> {
        Classes::new(classes::Ports {
            repository: self.classes.repository.as_ref(),
            studies: self.classes.studies.as_ref(),
            notes: self.classes.notes.as_ref(),
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        })
    }

    pub fn cards(&self) -> Cards<'_> {
        Cards::new(cards::Ports {
            repository: self.cards.as_ref(),
            studies: self.studies.as_ref(),
            scheduler: self.scheduler.as_ref(),
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        })
        .with_models(self.tuning.models())
    }

    pub fn card_image(&self, space: SpaceId, hash: Sha256) -> Option<(ImageType, Vec<u8>)> {
        if !self.card_images.holds_image(space, hash).ok()? {
            return None;
        }
        let bytes = self.blobs.get(hash).ok()?;
        Some((ImageType::detect(&bytes)?, bytes))
    }

    pub fn notes(&self) -> Notes<'_> {
        Notes::new(Ports {
            repository: self.notes.as_ref(),
            reach: self.reach.as_ref(),
            blobs: self.blobs.as_ref(),
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        })
    }
}
