use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use brain::{EmbedError, Embedder, Model, ModelName};
use fastembed::{InitOptionsUserDefined, Pooling, TextEmbedding, TokenizerFiles, UserDefinedEmbeddingModel};
use ort::environment::Environment;
use ort::ep::DirectML;

use crate::{ModelFile, ModelStore};

const BATCH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    DirectMl,
    Cpu,
}

pub fn with_fallback<T, E>(preferred: Device, mut load: impl FnMut(Device) -> Result<T, E>) -> Result<(Device, T), E> {
    if preferred != Device::Cpu
        && let Ok(loaded) = load(preferred)
    {
        return Ok((preferred, loaded));
    }
    load(Device::Cpu).map(|loaded| (Device::Cpu, loaded))
}

struct Loaded {
    name: String,
    device: Device,
    model: TextEmbedding,
}

pub struct LocalEmbedder {
    // The model to index with first, then the ones an index may still be using.
    stores: Vec<Arc<ModelStore>>,
    preferred: Device,
    // One slot: two models never share the graphics memory.
    loaded: Mutex<Option<Loaded>>,
}

impl LocalEmbedder {
    pub fn new(store: Arc<ModelStore>, preferred: Device) -> Self {
        Self {
            stores: vec![store],
            preferred,
            loaded: Mutex::new(None),
        }
    }

    #[must_use]
    pub fn with_previous(mut self, store: Arc<ModelStore>) -> Self {
        self.stores.push(store);
        self
    }

    pub fn loaded_on(&self) -> Option<Device> {
        self.slot().as_ref().map(|loaded| loaded.device)
    }

    fn slot(&self) -> MutexGuard<'_, Option<Loaded>> {
        self.loaded.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn load(&self, model: &Model, preferred: Device) -> Result<Loaded, EmbedError> {
        let named = |store: &&Arc<ModelStore>| store.spec().name == model.name.0;
        let store = self.stores.iter().find(named).filter(|store| store.installed());
        let store = store.ok_or(EmbedError::Missing)?;
        let opened = with_fallback(preferred, |device| Self::open(store, device)).map_err(|error| {
            // A file that no longer matches is discarded, so that it can be downloaded again.
            match store.verify() {
                Ok(()) => error,
                Err(_) => EmbedError::Corrupt,
            }
        });
        opened.map(|(device, opened)| Loaded {
            name: model.name.0.clone(),
            device,
            model: opened,
        })
    }

    fn open(store: &ModelStore, device: Device) -> Result<TextEmbedding, EmbedError> {
        let spec = store.spec();
        let read = |file: &ModelFile| std::fs::read(store.path(&file.path)).map_err(|error| failed(&error.kind()));
        let tokenizer = TokenizerFiles {
            tokenizer_file: read(&spec.tokenizer)?,
            config_file: read(&spec.config)?,
            special_tokens_map_file: read(&spec.special_tokens)?,
            tokenizer_config_file: read(&spec.tokenizer_config)?,
        };
        let mut model = UserDefinedEmbeddingModel::new(read(&spec.graph)?, tokenizer).with_pooling(Pooling::Cls);
        for weights in &spec.weights {
            // The graph names its outside data relative to its own folder.
            let name = weights.path.rsplit('/').next().unwrap_or(&weights.path);
            model = model.with_external_initializer(name.to_owned(), read(weights)?);
        }
        let mut options = InitOptionsUserDefined::new()
            .with_max_length(spec.max_tokens)
            .with_environment(environment()?);
        if device == Device::DirectMl {
            options = options.with_execution_providers(vec![DirectML::default().build().error_on_failure()]);
        }
        TextEmbedding::try_new_from_user_defined(model, options).map_err(|error| failed(&error))
    }
}

impl Embedder for LocalEmbedder {
    fn installed(&self) -> Option<Model> {
        let store = self.stores.first()?;
        let spec = store.spec();
        store.installed().then(|| Model {
            name: ModelName(spec.name.clone()),
            dimensions: spec.dimensions,
        })
    }

    fn embed(&self, model: &Model, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let mut slot = self.slot();
        let mut loaded = match slot.take().filter(|loaded| loaded.name == model.name.0) {
            Some(loaded) => loaded,
            None => self.load(model, self.preferred)?,
        };
        match loaded.model.embed(texts, Some(BATCH)) {
            Ok(vectors) => {
                *slot = Some(loaded);
                Ok(vectors)
            }
            // A graphics card can also fail while it runs, out of memory for one.
            Err(_) if loaded.device == Device::DirectMl => {
                drop(loaded);
                let mut loaded = self.load(model, Device::Cpu)?;
                let vectors = loaded.model.embed(texts, Some(BATCH)).map_err(|error| failed(&error))?;
                *slot = Some(loaded);
                Ok(vectors)
            }
            Err(error) => Err(failed(&error)),
        }
    }

    fn release(&self) {
        *self.slot() = None;
    }

    fn retire(&self, kept: &Model) {
        let mut slot = self.slot();
        if slot.as_ref().is_some_and(|loaded| loaded.name != kept.name.0) {
            *slot = None;
        }
        for store in self.stores.iter().filter(|store| store.spec().name != kept.name.0) {
            // What cannot be removed now is tried again after the next indexing.
            let _ = store.remove();
        }
    }
}

fn failed(error: &dyn std::fmt::Debug) -> EmbedError {
    EmbedError::Failed(format!("{error:?}"))
}

fn environment() -> Result<Environment, EmbedError> {
    static SHARED: OnceLock<Result<Environment, String>> = OnceLock::new();
    let shared = SHARED.get_or_init(|| {
        let built = ort::init().with_telemetry(false).build();
        built.map_err(|error| error.to_string())
    });
    shared.clone().map_err(EmbedError::Failed)
}
