use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use sync::{
    CancelToken, CardGenerator, CardOutput, CardTask, Concept, ConceptExtractor, ConceptTask, ProviderError,
    decode_cards, decode_concepts,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Behavior {
    Answer(Vec<u8>),
    OutOfQuota,
    ProposedThroughTools,
    Hang,
}

#[derive(Debug, Default)]
pub struct FakeProvider {
    script: Mutex<VecDeque<Behavior>>,
    card_tasks: Mutex<Vec<CardTask>>,
}

impl FakeProvider {
    pub fn answering(behaviors: impl IntoIterator<Item = Behavior>) -> Self {
        Self {
            script: Mutex::new(behaviors.into_iter().collect()),
            card_tasks: Mutex::default(),
        }
    }

    pub fn push(&self, behavior: Behavior) {
        self.script
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(behavior);
    }

    pub fn card_tasks(&self) -> Vec<CardTask> {
        self.card_tasks.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn run(&self, timeout: Duration, cancel: &CancelToken) -> Result<Option<Vec<u8>>, ProviderError> {
        if cancel.is_cancelled() {
            return Err(ProviderError::Cancelled);
        }
        let next = self.script.lock().unwrap_or_else(PoisonError::into_inner).pop_front();
        match next {
            Some(Behavior::Answer(bytes)) => Ok(Some(bytes)),
            Some(Behavior::ProposedThroughTools) => Ok(None),
            Some(Behavior::OutOfQuota) => Err(ProviderError::QuotaExhausted),
            Some(Behavior::Hang) => {
                let started = Instant::now();
                loop {
                    if cancel.is_cancelled() {
                        return Err(ProviderError::Cancelled);
                    }
                    if started.elapsed() >= timeout {
                        return Err(ProviderError::TimedOut);
                    }
                    thread::sleep(Duration::from_millis(5));
                }
            }
            None => Err(ProviderError::Failed),
        }
    }
}

impl CardGenerator for FakeProvider {
    fn generate(&self, task: &CardTask, cancel: &CancelToken) -> Result<CardOutput, ProviderError> {
        self.card_tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(task.clone());
        match self.run(task.config.timeout, cancel)? {
            Some(response) => decode_cards(&response).map(CardOutput::Cards),
            None => Ok(CardOutput::Delegated),
        }
    }
}

impl ConceptExtractor for FakeProvider {
    fn extract(&self, task: &ConceptTask, cancel: &CancelToken) -> Result<Vec<Concept>, ProviderError> {
        let response = self.run(task.config.timeout, cancel)?;
        decode_concepts(&response.ok_or(ProviderError::InvalidResponse)?)
    }
}
