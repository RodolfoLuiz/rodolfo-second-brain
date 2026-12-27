use std::path::PathBuf;
use std::sync::Arc;

use brain::{ChunkIndex, Embedder, IndexError};
use cards::{DraftRepository, Drafting, DraftingPorts, Meaning, Studies};
use kernel::{Clock, IdGenerator, SettingStore, SpaceId, SyncRunId};
use notes::NoteRepository;
use reading::BookRepository;
use sync::{
    BrainIndex, CancelToken, IndexingError, Library, LlmConfig, ProviderCheck, ProviderStatus, Providers, QueueError,
    SyncError, SyncPorts, SyncRepository, Synchronizer, embed_pending,
};

use crate::search::ModelLease;

#[derive(Clone)]
pub struct Assistant {
    pub queue: Arc<dyn SyncRepository>,
    pub drafts: Arc<dyn DraftRepository>,
    pub studies: Arc<dyn Studies>,
    pub origins: Arc<dyn cards::Origins>,
    pub notes: Arc<dyn NoteRepository>,
    pub books: Arc<dyn BookRepository>,
    pub index: Arc<dyn ChunkIndex>,
    pub embedder: Arc<dyn Embedder>,
    pub model_lease: Arc<ModelLease>,
    pub meaning: Arc<dyn Meaning>,
    pub providers: Arc<Providers>,
    pub provider_check: Arc<dyn ProviderCheck>,
    pub settings: Arc<dyn SettingStore>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
    pub scratch: PathBuf,
}

impl Assistant {
    pub fn sync<T>(&self, work: impl FnOnce(Synchronizer<'_>) -> T) -> T {
        let inbox: &dyn DraftRepository = self.drafts.as_ref();
        let library = Library::new(self.notes.as_ref(), self.books.as_ref());
        let brain = BrainIndex {
            index: self.index.as_ref(),
            library,
            ids: self.ids.as_ref(),
        };
        work(Synchronizer::new(SyncPorts {
            queue: self.queue.as_ref(),
            inbox,
            studies: self.studies.as_ref(),
            origins: self.origins.as_ref(),
            library,
            brain: &brain,
            providers: self.providers.as_ref(),
            config: self.config(),
            settings: self.settings.as_ref(),
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
            meaning: Some(self.meaning.as_ref()),
        }))
    }

    pub fn brain<T>(&self, work: impl FnOnce(&BrainIndex<'_>) -> T) -> T {
        work(&BrainIndex {
            index: self.index.as_ref(),
            library: Library::new(self.notes.as_ref(), self.books.as_ref()),
            ids: self.ids.as_ref(),
        })
    }

    // Writes what a finished Sync covered and the brain lacks, then the vectors of whatever misses them.
    // `spaces` are every space, so that a change of model waits for all of them.
    pub fn index(&self, spaces: &[SpaceId], catch_up: bool, cancel: &CancelToken) -> Result<(), IndexingError> {
        let studies = if catch_up {
            self.studies.active_studies().unwrap_or_default()
        } else {
            Vec::new()
        };
        let mut caught = Ok(());
        for study in studies {
            if cancel.is_cancelled() {
                break;
            }
            if let Err(error) = self.sync(|sync| sync.catch_up(study)) {
                caught = Err(IndexingError::Index(IndexError::Storage(error.to_string())));
            }
        }
        let embedder = self.model_lease.sparing(self.embedder.as_ref(), cancel);
        embed_pending(self.index.as_ref(), &embedder, spaces, cancel, &mut |_| {})?;
        caught
    }

    pub fn config(&self) -> LlmConfig<'_> {
        LlmConfig::new(self.settings.as_ref())
    }

    pub fn drafting(&self) -> Drafting<'_> {
        Drafting::new(DraftingPorts {
            drafts: self.drafts.as_ref(),
            studies: self.studies.as_ref(),
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
            meaning: Some(self.meaning.as_ref()),
        })
    }

    pub fn check(&self) -> ProviderStatus {
        self.provider_check.check()
    }

    pub fn runs(&self, space: SpaceId) -> Result<Vec<SyncRunId>, QueueError> {
        self.queue.runs(space)
    }

    // Only the single app instance may call this, and before it starts any run.
    pub fn recover(&self) -> Result<usize, SyncError> {
        self.sync(|sync| sync.recover())
    }
}
