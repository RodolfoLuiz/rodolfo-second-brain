use std::sync::Arc;

use kernel::{BlobStore, Clock, IdGenerator};
use reading::{BookRepository, EpubInspector, Ports, Reading, StudyClasses, StudySpaces};

#[derive(Clone)]
pub struct Library {
    pub books: Arc<dyn BookRepository>,
    pub studies: Arc<dyn StudySpaces>,
    pub classes: Arc<dyn StudyClasses>,
    pub inspector: Arc<dyn EpubInspector>,
    pub blobs: Arc<dyn BlobStore>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
}

impl Library {
    pub fn reading(&self) -> Reading<'_> {
        Reading::new(Ports {
            repository: self.books.as_ref(),
            studies: self.studies.as_ref(),
            classes: self.classes.as_ref(),
            inspector: self.inspector.as_ref(),
            blobs: self.blobs.as_ref(),
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        })
    }
}
