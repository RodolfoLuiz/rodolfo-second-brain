#![cfg(test)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use brain::{EmbedError, Embedder, Model};
use driving_desktop::search::{MODEL_KEPT, ModelLease};

#[derive(Default)]
struct Counting(AtomicUsize);

impl Embedder for Counting {
    fn installed(&self) -> Option<Model> {
        None
    }

    fn embed(&self, _: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        Ok(Vec::new())
    }

    fn release(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn indexing_that_ends_unloads_the_model_only_if_no_search_wants_it() {
    let (lease, model) = (ModelLease::default(), Counting::default());

    lease.sparing(&model).release();
    assert_eq!(model.0.load(Ordering::SeqCst), 1);

    lease.ask(Instant::now());
    lease.sparing(&model).release();
    assert_eq!(model.0.load(Ordering::SeqCst), 1);
}

#[test]
fn the_model_stays_for_a_while_after_the_last_question_and_then_leaves_once() {
    let (lease, model) = (ModelLease::default(), Counting::default());
    let asked = Instant::now();
    assert!(!lease.expired(asked), "nothing was asked");
    lease.ask(asked);

    assert!(!lease.expired(asked + MODEL_KEPT - Duration::from_secs(1)));
    assert!(lease.expired(asked + MODEL_KEPT));
    assert!(!lease.expired(asked + MODEL_KEPT), "only once");
    lease.sparing(&model).release();
    assert_eq!(model.0.load(Ordering::SeqCst), 1);
}
