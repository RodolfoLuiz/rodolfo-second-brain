use std::path::PathBuf;
use std::sync::Arc;

use cards::{DraftRepository, Drafting, DraftingPorts, Studies};
use kernel::{Clock, IdGenerator, SettingStore, SpaceId, SyncRunId};
use notes::NoteRepository;
use reading::BookRepository;
use sync::{
    Brain, Library, LlmConfig, ProviderCheck, ProviderStatus, Providers, QueueError, SyncError, SyncPorts,
    SyncRepository, Synchronizer,
};

#[derive(Clone)]
pub struct Assistant {
    pub queue: Arc<dyn SyncRepository>,
    pub drafts: Arc<dyn DraftRepository>,
    pub studies: Arc<dyn Studies>,
    pub origins: Arc<dyn cards::Origins>,
    pub notes: Arc<dyn NoteRepository>,
    pub books: Arc<dyn BookRepository>,
    pub brain: Arc<dyn Brain>,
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
        work(Synchronizer::new(SyncPorts {
            queue: self.queue.as_ref(),
            inbox,
            studies: self.studies.as_ref(),
            origins: self.origins.as_ref(),
            library: Library::new(self.notes.as_ref(), self.books.as_ref()),
            brain: self.brain.as_ref(),
            providers: self.providers.as_ref(),
            config: self.config(),
            settings: self.settings.as_ref(),
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        }))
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
