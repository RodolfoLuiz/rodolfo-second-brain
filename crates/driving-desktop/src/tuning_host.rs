use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use cards::{
    CardRepository, ModelId, ModelRepository, ModelTrainer, Scheduler, Studies, Tuning, TuningError, TuningOutcome,
    TuningPorts,
};
use kernel::{Clock, IdGenerator, SpaceId};

use crate::journal::{Journal, Subject};

const FIRST_CHECK: Duration = Duration::from_secs(20);
const NEXT_CHECK: Duration = Duration::from_secs(3600);

pub struct TuningParts {
    pub cards: Arc<dyn CardRepository>,
    pub models: Arc<dyn ModelRepository>,
    pub studies: Arc<dyn Studies>,
    pub scheduler: Arc<dyn Scheduler>,
    pub trainer: Arc<dyn ModelTrainer>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
    pub journal: Arc<dyn Journal>,
}

#[derive(Default)]
struct State {
    busy: bool,
    holds: usize,
    closed: bool,
    started: bool,
}

struct Inner {
    parts: TuningParts,
    state: Mutex<State>,
}

// Adjusts the memory models away from the screen, one study at a time.
#[derive(Clone)]
pub struct TuningCenter {
    inner: Arc<Inner>,
}

// While one exists, no evaluation starts.
pub struct Hold(Arc<Inner>);

impl Drop for Hold {
    fn drop(&mut self) {
        let mut state = lock(&self.0.state);
        state.holds = state.holds.saturating_sub(1);
    }
}

struct Claim<'a>(&'a Mutex<State>);

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        lock(self.0).busy = false;
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl TuningCenter {
    pub fn new(parts: TuningParts) -> Self {
        Self {
            inner: Arc::new(Inner {
                parts,
                state: Mutex::default(),
            }),
        }
    }

    pub fn models(&self) -> &dyn ModelRepository {
        self.inner.parts.models.as_ref()
    }

    pub fn tuning(&self) -> Tuning<'_> {
        let parts = &self.inner.parts;
        Tuning::new(TuningPorts {
            cards: parts.cards.as_ref(),
            models: parts.models.as_ref(),
            studies: parts.studies.as_ref(),
            scheduler: parts.scheduler.as_ref(),
            trainer: parts.trainer.as_ref(),
            clock: parts.clock.as_ref(),
            ids: parts.ids.as_ref(),
        })
    }

    // For the opening of the app: finishes what an interrupted activation left behind.
    pub fn recover(&self) {
        if self.tuning().settle_all().is_err() {
            self.record("model.recover", Subject::App, "failed");
        }
    }

    // Evaluates the studies that are due and returns how many evaluations were made.
    pub fn run_due(&self) -> usize {
        let Ok(studies) = self.inner.parts.studies.active_studies() else {
            self.record("model.evaluate", Subject::App, "failed");
            return 0;
        };
        studies.into_iter().filter(|&space| self.evaluate(space)).count()
    }

    fn evaluate(&self, space: SpaceId) -> bool {
        let Some(claim) = self.claim() else {
            return false;
        };
        let outcome = self.tuning().evaluate(space);
        drop(claim);
        let code = match outcome {
            Ok(TuningOutcome::Activated(_)) => "activated",
            Ok(TuningOutcome::Kept(_)) => "kept",
            Ok(_) => return false,
            Err(_) => "failed",
        };
        self.record("model.evaluate", Subject::Space(space), code);
        code != "failed"
    }

    fn record(&self, operation: &'static str, subject: Subject, outcome: &'static str) {
        self.inner.parts.journal.record(operation, subject, outcome);
    }

    // `None` while an evaluation runs.
    pub fn restore(&self, space: SpaceId, version: &ModelId) -> Option<Result<(), TuningError>> {
        let _claim = self.claim()?;
        Some(self.tuning().restore(space, version))
    }

    fn claim(&self) -> Option<Claim<'_>> {
        let mut state = lock(&self.inner.state);
        if state.busy || state.holds > 0 || state.closed {
            return None;
        }
        state.busy = true;
        Some(Claim(&self.inner.state))
    }

    pub fn start(&self) {
        if std::mem::replace(&mut lock(&self.inner.state).started, true) {
            return;
        }
        let center = self.clone();
        thread::spawn(move || {
            thread::sleep(FIRST_CHECK);
            while !lock(&center.inner.state).closed {
                center.run_due();
                thread::sleep(NEXT_CHECK);
            }
        });
    }

    pub fn busy(&self) -> bool {
        lock(&self.inner.state).busy
    }

    // `None` while an evaluation runs.
    pub fn hold(&self) -> Option<Hold> {
        let mut state = lock(&self.inner.state);
        if state.busy {
            return None;
        }
        state.holds += 1;
        Some(Hold(Arc::clone(&self.inner)))
    }

    pub fn shutdown(&self) {
        lock(&self.inner.state).closed = true;
    }
}

#[cfg(test)]
mod tests {
    use cards::{Comparison, Fitted, ReviewSequence, TrainerError, Trial};
    use testkit::{FakeClock, FakeSpaces, InMemoryCards, InMemoryModels, SequentialIds};
    use time::UtcOffset;
    use time::macros::datetime;

    use super::*;

    struct Untrained;

    impl ModelTrainer for Untrained {
        fn compare(&self, _: Trial<'_>) -> Result<Comparison, TrainerError> {
            Err(TrainerError::NotEnoughData)
        }

        fn fit(&self, _: &[ReviewSequence]) -> Result<Fitted, TrainerError> {
            Err(TrainerError::NotEnoughData)
        }
    }

    struct Silent;

    impl Journal for Silent {
        fn record(&self, _: &'static str, _: Subject, _: &'static str) {}
    }

    #[test]
    fn a_panic_while_working_does_not_leave_the_center_busy() {
        let center = TuningCenter::new(TuningParts {
            cards: Arc::new(InMemoryCards::default()),
            models: Arc::new(InMemoryModels::default()),
            studies: Arc::new(FakeSpaces::default()),
            scheduler: Arc::new(testkit::FakeScheduler),
            trainer: Arc::new(Untrained),
            clock: Arc::new(FakeClock::new(datetime!(2026-01-05 12:00 UTC), UtcOffset::UTC)),
            ids: Arc::new(SequentialIds::default()),
            journal: Arc::new(Silent),
        });
        let working = center.clone();

        let ended = thread::spawn(move || {
            let _claim = working.claim();
            assert!(!working.busy(), "stops halfway");
        });

        assert!(ended.join().is_err());
        assert!(!center.busy());
        assert!(center.hold().is_some());
    }
}
