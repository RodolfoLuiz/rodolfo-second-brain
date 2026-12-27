use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use brain::{EmbedError, Embedder, Found, IndexError, Model, QueryVector, Search};
use spaces::SearchScope;

use crate::assistant::Assistant;

// Loading the model takes seconds and gigabytes, so it stays for the next questions and leaves when they stop.
pub const MODEL_KEPT: Duration = Duration::from_secs(300);

// Says whether a search still wants the model, which indexing shares.
#[derive(Default)]
pub struct ModelLease(Mutex<Option<Instant>>);

impl ModelLease {
    fn asked(&self) -> MutexGuard<'_, Option<Instant>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn ask(&self, now: Instant) {
        *self.asked() = Some(now);
    }

    pub fn expired(&self, now: Instant) -> bool {
        let mut asked = self.asked();
        let expired = asked.is_some_and(|asked| now.saturating_duration_since(asked) >= MODEL_KEPT);
        if expired {
            *asked = None;
        }
        expired
    }

    pub fn sparing<'a>(&'a self, embedder: &'a dyn Embedder) -> Sparing<'a> {
        Sparing { lease: self, embedder }
    }
}

pub struct Sparing<'a> {
    lease: &'a ModelLease,
    embedder: &'a dyn Embedder,
}

impl Embedder for Sparing<'_> {
    fn installed(&self) -> Option<Model> {
        self.embedder.installed()
    }

    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        self.embedder.embed(texts)
    }

    fn release(&self) {
        if self.lease.asked().is_none() {
            self.embedder.release();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Without {
    Model,
    Index,
    Failure,
}

impl Assistant {
    pub fn find_words(&self, scope: &SearchScope, question: &str) -> Result<Vec<Found>, IndexError> {
        Search::new(self.index.as_ref()).run(scope, question, None)
    }

    pub fn find_meaning(&self, scope: &SearchScope, question: &str) -> Result<Result<Vec<Found>, Without>, IndexError> {
        let Some(model) = self.embedder.installed() else {
            return Ok(Err(Without::Model));
        };
        if self.index.active_model()?.as_ref() != Some(&model) {
            return Ok(Err(Without::Index));
        }
        self.model_lease.ask(Instant::now());
        let vectors = match self.embedder.embed(&[question.to_owned()]) {
            Ok(vectors) => vectors,
            Err(EmbedError::Missing) => return Ok(Err(Without::Model)),
            Err(_) => return Ok(Err(Without::Failure)),
        };
        let Some(values) = vectors.first() else {
            return Ok(Err(Without::Failure));
        };
        let vector = QueryVector {
            model: &model.name,
            values,
        };
        let found = Search::new(self.index.as_ref()).run(scope, question, Some(vector));
        match found {
            Err(IndexError::InvalidVector) => Ok(Err(Without::Failure)),
            found => found.map(Ok),
        }
    }

    pub fn warm_up(&self) {
        let Some(model) = self.embedder.installed() else {
            return;
        };
        if self.index.active_model().ok().flatten().as_ref() == Some(&model) {
            self.model_lease.ask(Instant::now());
            // A failure shows when a question is asked.
            let _ = self.embedder.embed(&[".".to_owned()]);
        }
    }
}
