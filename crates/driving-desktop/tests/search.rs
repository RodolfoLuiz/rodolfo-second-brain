#![cfg(test)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use brain::{EmbedError, Embedder, Model, ModelName};
use driving_desktop::search::{MODEL_KEPT, ModelLease};
use sync::CancelToken;

#[derive(Default)]
struct Counting(AtomicUsize);

impl Embedder for Counting {
    fn installed(&self) -> Option<Model> {
        None
    }

    fn embed(&self, _: &Model, _: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        Ok(Vec::new())
    }

    fn release(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }

    fn retire(&self, _: &Model) {}
}

fn model(name: &str) -> Model {
    Model {
        name: ModelName(name.to_owned()),
        dimensions: 2,
    }
}

#[test]
fn indexing_that_ends_unloads_the_model_only_if_no_search_wants_it() {
    let (lease, model) = (ModelLease::default(), Counting::default());

    let cancel = CancelToken::default();
    lease.sparing(&model, &cancel).release();
    assert_eq!(model.0.load(Ordering::SeqCst), 1);

    lease.ask(Instant::now(), &ModelName("a".to_owned()));
    lease.sparing(&model, &cancel).release();
    assert_eq!(model.0.load(Ordering::SeqCst), 1);
}

#[test]
fn the_model_stays_for_a_while_after_the_last_question_and_then_leaves_once() {
    let (lease, model) = (ModelLease::default(), Counting::default());
    let asked = Instant::now();
    assert!(!lease.expired(asked), "nothing was asked");
    lease.ask(asked, &ModelName("a".to_owned()));

    assert!(!lease.expired(asked + MODEL_KEPT - Duration::from_secs(1)));
    assert!(lease.expired(asked + MODEL_KEPT));
    assert!(!lease.expired(asked + MODEL_KEPT), "only once");
    lease.sparing(&model, &CancelToken::default()).release();
    assert_eq!(model.0.load(Ordering::SeqCst), 1);
}

#[test]
fn indexing_with_another_model_gives_way_to_a_question_and_the_same_model_does_not() {
    let (lease, embedder) = (ModelLease::default(), Counting::default());
    let cancel = CancelToken::default();
    lease.ask(Instant::now(), &ModelName("antigo".to_owned()));

    let same = lease.sparing(&embedder, &cancel).embed(&model("antigo"), &[]);
    assert_eq!(same, Ok(Vec::new()));

    let waiting = cancel.clone();
    let stop = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        waiting.cancel();
    });
    let started = Instant::now();
    let other = lease.sparing(&embedder, &cancel).embed(&model("novo"), &[]);
    assert_eq!(other, Err(EmbedError::Missing), "cancelled while giving way");
    assert!(started.elapsed() >= Duration::from_millis(300));
    stop.join().expect("cancel");
}
