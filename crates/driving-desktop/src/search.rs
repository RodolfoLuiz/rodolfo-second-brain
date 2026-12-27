use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

pub use brain::Without;
use brain::{EmbedError, Embedder, Found, IndexError, Model, ModelName, Search, by_meaning};
use spaces::SearchScope;
use sync::CancelToken;

use crate::assistant::Assistant;

// Loading the model takes seconds and gigabytes, so it stays for the next questions and leaves when they stop.
pub const MODEL_KEPT: Duration = Duration::from_secs(300);
// While a model is changing, indexing with the new one waits this long after a question to the old one, so
// that the two are not loaded in turns.
pub const INDEXING_YIELDS: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_millis(100);

// Says whether a search still wants a model, which indexing shares.
#[derive(Default)]
pub struct ModelLease(Mutex<Option<(Instant, ModelName)>>);

impl ModelLease {
    fn asked(&self) -> MutexGuard<'_, Option<(Instant, ModelName)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn ask(&self, now: Instant, model: &ModelName) {
        *self.asked() = Some((now, model.clone()));
    }

    fn elsewhere(&self, model: &ModelName) -> bool {
        let asked = self.asked();
        asked
            .as_ref()
            .is_some_and(|(when, wanted)| wanted != model && when.elapsed() < INDEXING_YIELDS)
    }

    pub fn expired(&self, now: Instant) -> bool {
        let mut asked = self.asked();
        let expired = asked
            .as_ref()
            .is_some_and(|(when, _)| now.saturating_duration_since(*when) >= MODEL_KEPT);
        if expired {
            *asked = None;
        }
        expired
    }

    // The embedder of whoever answers questions: each one asked keeps the model.
    pub fn asking<'a>(&'a self, embedder: &'a dyn Embedder) -> Asking<'a> {
        Asking { lease: self, embedder }
    }

    pub fn sparing<'a>(&'a self, embedder: &'a dyn Embedder, cancel: &'a CancelToken) -> Sparing<'a> {
        Sparing {
            lease: self,
            embedder,
            cancel,
        }
    }
}

// A model that lives beside whoever asks now and then, and gives its memory back once left alone.
pub struct IdleModel {
    pub embedder: Arc<dyn Embedder>,
    pub lease: Arc<ModelLease>,
}

impl IdleModel {
    pub fn new(embedder: Arc<dyn Embedder>) -> Self {
        Self {
            embedder,
            lease: Arc::default(),
        }
    }

    // Called now and then with the time.
    pub fn release_if_idle(&self, now: Instant) {
        if self.lease.expired(now) {
            self.embedder.release();
        }
    }
}

pub struct Asking<'a> {
    lease: &'a ModelLease,
    embedder: &'a dyn Embedder,
}

impl Embedder for Asking<'_> {
    fn installed(&self) -> Option<Model> {
        self.embedder.installed()
    }

    fn embed(&self, model: &Model, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        self.lease.ask(Instant::now(), &model.name);
        self.embedder.embed(model, texts)
    }

    fn release(&self) {
        self.embedder.release();
    }

    fn retire(&self, kept: &Model) {
        self.embedder.retire(kept);
    }
}

pub struct Sparing<'a> {
    lease: &'a ModelLease,
    embedder: &'a dyn Embedder,
    cancel: &'a CancelToken,
}

impl Embedder for Sparing<'_> {
    fn installed(&self) -> Option<Model> {
        self.embedder.installed()
    }

    fn embed(&self, model: &Model, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        while self.lease.elsewhere(&model.name) {
            if self.cancel.is_cancelled() {
                return Err(EmbedError::Missing);
            }
            std::thread::sleep(PAUSE);
        }
        self.embedder.embed(model, texts)
    }

    fn release(&self) {
        if self.lease.asked().is_none() {
            self.embedder.release();
        }
    }

    fn retire(&self, kept: &Model) {
        self.embedder.retire(kept);
    }
}

impl Assistant {
    pub fn find_words(&self, scope: &SearchScope, question: &str) -> Result<Vec<Found>, IndexError> {
        Search::new(self.index.as_ref()).run(scope, question, None)
    }

    pub fn find_meaning(&self, scope: &SearchScope, question: &str) -> Result<Result<Vec<Found>, Without>, IndexError> {
        self.find_meaning_of(scope, question, question)
    }

    pub(crate) fn find_meaning_of(
        &self,
        scope: &SearchScope,
        question: &str,
        words: &str,
    ) -> Result<Result<Vec<Found>, Without>, IndexError> {
        let embedder = self.model_lease.asking(self.embedder.as_ref());
        by_meaning(self.index.as_ref(), &embedder, scope, question, words)
    }

    pub fn warm_up(&self) {
        let Ok(Some(model)) = self.index.active_model() else {
            return;
        };
        self.model_lease.ask(Instant::now(), &model.name);
        // A failure shows when a question is asked.
        let _ = self.embedder.embed(&model, &[".".to_owned()]);
    }
}
