use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use brain::{EmbedError, Embedder, Found, IndexError, Model, ModelName, QueryVector, Search};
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

    pub fn sparing<'a>(&'a self, embedder: &'a dyn Embedder, cancel: &'a CancelToken) -> Sparing<'a> {
        Sparing {
            lease: self,
            embedder,
            cancel,
        }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Without {
    Model,
    Index,
    // The files of the model the index was built with are gone, and the new one has not finished.
    PreviousModel,
    Failure,
}

impl Assistant {
    pub fn find_words(&self, scope: &SearchScope, question: &str) -> Result<Vec<Found>, IndexError> {
        Search::new(self.index.as_ref()).run(scope, question, None)
    }

    pub fn find_meaning(&self, scope: &SearchScope, question: &str) -> Result<Result<Vec<Found>, Without>, IndexError> {
        let Some(mut model) = self.index.active_model()? else {
            return Ok(Err(self
                .embedder
                .installed()
                .map_or(Without::Model, |_| Without::Index)));
        };
        loop {
            self.model_lease.ask(Instant::now(), &model.name);
            let vectors = match self.embedder.embed(&model, &[question.to_owned()]) {
                Ok(vectors) => vectors,
                Err(EmbedError::Missing) => {
                    // The index may have moved to the new model since it was read.
                    let now = self.index.active_model()?;
                    if let Some(changed) = now.filter(|now| *now != model) {
                        model = changed;
                        continue;
                    }
                    let other = self.embedder.installed().is_some_and(|installed| installed != model);
                    return Ok(Err(if other { Without::PreviousModel } else { Without::Model }));
                }
                Err(_) => return Ok(Err(Without::Failure)),
            };
            let Some(values) = vectors.first() else {
                return Ok(Err(Without::Failure));
            };
            let vector = QueryVector {
                model: &model.name,
                values,
            };
            return match Search::new(self.index.as_ref()).run(scope, question, Some(vector)) {
                Err(IndexError::InvalidVector) => Ok(Err(Without::Failure)),
                found => found.map(Ok),
            };
        }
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
