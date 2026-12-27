use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use brain::{Embedder, ModelName};
use cards::Meaning;

use crate::search::ModelLease;

#[derive(Default)]
struct Known {
    model: Option<ModelName>,
    vectors: HashMap<String, Vec<f32>>,
}

// The questions of cards as the installed model sees them, computed once while the program runs.
pub struct CardMeaning {
    embedder: Arc<dyn Embedder>,
    lease: Arc<ModelLease>,
    known: Mutex<Known>,
}

impl CardMeaning {
    pub fn new(embedder: Arc<dyn Embedder>, lease: Arc<ModelLease>) -> Self {
        Self {
            embedder,
            lease,
            known: Mutex::default(),
        }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Meaning for CardMeaning {
    fn prepare(&self, texts: &[String]) {
        let Some(model) = self.embedder.installed() else {
            return;
        };
        let missing: Vec<String> = {
            let mut known = self.known();
            if known.model.as_ref() != Some(&model.name) {
                *known = Known {
                    model: Some(model.name.clone()),
                    vectors: HashMap::new(),
                };
            }
            let new = texts.iter().filter(|text| !known.vectors.contains_key(*text));
            new.cloned().collect()
        };
        if missing.is_empty() {
            return;
        }
        self.lease.ask(Instant::now(), &model.name);
        // Without vectors the cards are still compared by words.
        if let Ok(vectors) = self.embedder.embed(&model, &missing) {
            self.known().vectors.extend(missing.into_iter().zip(vectors));
        }
    }

    fn vector(&self, text: &str) -> Option<Vec<f32>> {
        self.known().vectors.get(text).cloned()
    }
}
