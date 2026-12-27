use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use brain::{EmbedError, Embedder, Model, ModelName};
use driving_desktop::model_host::{ModelHost, ModelOffer, ModelState};

const HOLD_LIMIT: Duration = Duration::from_secs(120);

// Stands for the real model in window tests, which drive it through files of one folder.
pub(crate) struct TestModel {
    folder: PathBuf,
    calls: AtomicUsize,
    arrived: AtomicBool,
}

impl TestModel {
    pub(crate) fn from_environment() -> Option<Self> {
        let folder = std::env::var_os("BRAIN_TEST_EMBEDDER")?;
        Some(Self {
            folder: PathBuf::from(folder),
            calls: AtomicUsize::new(0),
            arrived: AtomicBool::new(false),
        })
    }

    fn name(&self) -> Option<String> {
        std::fs::read_to_string(self.folder.join("installed")).ok()
    }

    // Earlier models still "on disk", one name a line.
    fn previous(&self) -> String {
        std::fs::read_to_string(self.folder.join("previous")).unwrap_or_default()
    }

    fn held(&self, call: usize) -> bool {
        let allowed = std::fs::read_to_string(self.folder.join("allow")).ok();
        allowed.is_some_and(|allowed| allowed.trim().parse().map_or(true, |allowed: usize| call > allowed))
    }
}

impl Embedder for TestModel {
    fn installed(&self) -> Option<Model> {
        self.name().map(|name| Model {
            name: ModelName(name),
            dimensions: 2,
        })
    }

    fn embed(&self, model: &Model, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        let current = self.name().is_some_and(|name| name == model.name.0);
        if !current && !self.previous().lines().any(|name| name == model.name.0) {
            return Err(EmbedError::Missing);
        }
        let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        let started = Instant::now();
        while current && self.held(call) && started.elapsed() < HOLD_LIMIT {
            std::thread::sleep(Duration::from_millis(50));
        }
        if self.folder.join("fail").exists() {
            return Err(EmbedError::Failed("modelo de teste".to_owned()));
        }
        // Texts with more of the letter z are farther in meaning from those without it.
        let far = |text: &String| vec![1.0, text.matches('z').count() as f32];
        Ok(texts.iter().map(far).collect())
    }

    fn release(&self) {}

    fn retire(&self, _: &Model) {
        let _ = std::fs::remove_file(self.folder.join("previous"));
    }
}

impl ModelHost for TestModel {
    fn offer(&self) -> ModelOffer {
        ModelOffer {
            name: "de teste".to_owned(),
            size: "1 MB".to_owned(),
            source: "teste".to_owned(),
            revision: "teste".to_owned(),
            license: "teste".to_owned(),
        }
    }

    fn state(&self) -> ModelState {
        match self.name() {
            Some(_) => ModelState::Installed,
            None => ModelState::Absent,
        }
    }

    fn take_arrival(&self) -> bool {
        self.arrived.swap(false, Ordering::SeqCst)
    }

    fn download(&self) {
        let written = std::fs::write(self.folder.join("installed"), "teste");
        self.arrived.store(written.is_ok(), Ordering::SeqCst);
    }

    fn cancel(&self) {}

    fn remove(&self) -> Result<(), String> {
        let _ = std::fs::remove_file(self.folder.join("previous"));
        std::fs::remove_file(self.folder.join("installed")).map_err(|error| error.to_string())
    }
}
