use std::path::PathBuf;
use std::sync::Arc;

use cards::{CardRepository, Cards, Scheduler, Studies};
use kernel::{BlobStore, Clock, IdGenerator, SettingStore};
use notes::{ExportTarget, NoteRepository, Notes, Ports, SpaceReach};
use spaces::{SpaceRepository, Spaces};

use crate::assistant::Assistant;
use crate::backup_host::BackupHost;
use crate::journal::Journal;
use crate::library::Library;

pub struct Services {
    pub spaces: Arc<dyn SpaceRepository>,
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
}

impl Services {
    pub fn spaces(&self) -> Spaces<'_> {
        Spaces::new(self.spaces.as_ref(), self.ids.as_ref())
    }

    pub fn cards(&self) -> Cards<'_> {
        Cards::new(cards::Ports {
            repository: self.cards.as_ref(),
            studies: self.studies.as_ref(),
            scheduler: self.scheduler.as_ref(),
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        })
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
