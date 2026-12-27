use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use adapter_embeddings::{Device, DownloadError, HUB, LocalEmbedder, ModelStore, SystemDisk, bge_m3};
use driving_desktop::journal::{Journal, Subject};
use driving_desktop::model_host::{ModelHost, ModelOffer, ModelState};

use crate::Layout;

#[derive(Default)]
struct Run {
    downloading: Option<(u64, u64)>,
    failure: Option<DownloadError>,
}

pub(crate) struct LocalModel {
    store: Arc<ModelStore>,
    // Models of earlier versions of the app, kept until the current one has indexed everything.
    previous: Vec<Arc<ModelStore>>,
    run: Arc<Mutex<Run>>,
    cancel: Arc<AtomicBool>,
    arrived: Arc<AtomicBool>,
    journal: Arc<dyn Journal>,
}

// Window tests never reach the hub.
fn origin() -> String {
    let test = std::env::var("BRAIN_TEST_MODEL_ORIGIN").ok();
    test.filter(|_| cfg!(debug_assertions))
        .unwrap_or_else(|| HUB.to_owned())
}

fn locked(run: &Mutex<Run>) -> MutexGuard<'_, Run> {
    run.lock().unwrap_or_else(PoisonError::into_inner)
}

fn amount(bytes: u64) -> String {
    const MB: u64 = 1 << 20;
    const GB: u64 = 1 << 30;
    if bytes < GB {
        format!("{} MB", bytes.div_ceil(MB))
    } else {
        format!("{},{:02} GB", bytes / GB, bytes % GB * 100 / GB)
    }
}

fn code(error: &DownloadError) -> &'static str {
    match error {
        DownloadError::Offline => "offline",
        DownloadError::Cancelled => "cancelled",
        DownloadError::NoSpace => "no_space",
        DownloadError::Corrupt(_) => "corrupt",
        DownloadError::Server(_) => "server",
        DownloadError::Io(_) => "io",
    }
}

fn sentence(error: &DownloadError) -> String {
    let text = error.to_string();
    let mut letters = text.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    format!("{first}{}.", letters.as_str())
}

impl LocalModel {
    pub(crate) fn new(layout: &Layout, journal: Arc<dyn Journal>) -> Self {
        let store = ModelStore::new(layout.models(), bge_m3(), &origin(), Arc::new(SystemDisk));
        Self {
            store: Arc::new(store),
            previous: Vec::new(),
            run: Arc::default(),
            cancel: Arc::default(),
            arrived: Arc::default(),
            journal,
        }
    }
}

impl LocalModel {
    pub(crate) fn embedder(&self) -> LocalEmbedder {
        self.embedder_on(Device::DirectMl)
    }

    pub(crate) fn embedder_on(&self, device: Device) -> LocalEmbedder {
        let embedder = LocalEmbedder::new(Arc::clone(&self.store), device);
        self.previous
            .iter()
            .cloned()
            .fold(embedder, LocalEmbedder::with_previous)
    }
}

impl ModelHost for LocalModel {
    fn take_arrival(&self) -> bool {
        self.arrived.swap(false, Ordering::SeqCst)
    }

    fn offer(&self) -> ModelOffer {
        let spec = self.store.spec();
        ModelOffer {
            name: "BGE-M3".to_owned(),
            size: amount(spec.size()),
            source: self.store.source(),
            revision: spec.revision.chars().take(8).collect(),
            license: spec.license.clone(),
        }
    }

    fn state(&self) -> ModelState {
        let run = locked(&self.run);
        if let Some((done, total)) = run.downloading {
            let progress = if self.cancel.load(Ordering::SeqCst) {
                "cancelando…".to_owned()
            } else {
                format!("{} de {}", amount(done), amount(total))
            };
            return ModelState::Downloading { progress };
        }
        if self.store.installed() {
            return ModelState::Installed;
        }
        match &run.failure {
            Some(error) => ModelState::Failed {
                message: sentence(error),
            },
            None => ModelState::Absent,
        }
    }

    fn download(&self) {
        {
            let mut run = locked(&self.run);
            if run.downloading.is_some() {
                return;
            }
            *run = Run {
                downloading: Some((0, self.store.spec().size())),
                failure: None,
            };
        }
        self.cancel.store(false, Ordering::SeqCst);
        let (store, run, cancel, journal) = (
            Arc::clone(&self.store),
            Arc::clone(&self.run),
            Arc::clone(&self.cancel),
            Arc::clone(&self.journal),
        );
        let arrived = Arc::clone(&self.arrived);
        std::thread::spawn(move || {
            journal.record("model.download", Subject::App, "started");
            let done = store.download(&cancel, &mut |done, total| {
                locked(&run).downloading = Some((done, total));
            });
            let outcome = done.as_ref().map_or_else(code, |()| "installed");
            journal.record("model.download", Subject::App, outcome);
            arrived.fetch_or(done.is_ok(), Ordering::SeqCst);
            *locked(&run) = Run {
                downloading: None,
                failure: done.err(),
            };
        });
    }

    fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    fn remove(&self) -> Result<(), String> {
        let mut all = std::iter::once(&self.store).chain(&self.previous);
        let removed = all.try_for_each(|store| store.remove());
        let outcome = removed.as_ref().map_or_else(code, |()| "removed");
        self.journal.record("model.remove", Subject::App, outcome);
        removed.map_err(|error| sentence(&error))
    }
}
