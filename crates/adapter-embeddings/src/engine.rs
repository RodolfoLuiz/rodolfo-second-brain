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

pub struct LocalEmbedder {
    store: Arc<ModelStore>,
    preferred: Device,
    loaded: Mutex<Option<(Device, TextEmbedding)>>,
}

impl LocalEmbedder {
    pub fn new(store: Arc<ModelStore>, preferred: Device) -> Self {
        Self {
            store,
            preferred,
            loaded: Mutex::new(None),
        }
    }

    pub fn loaded_on(&self) -> Option<Device> {
        self.slot().as_ref().map(|(device, _)| *device)
    }

    fn slot(&self) -> MutexGuard<'_, Option<(Device, TextEmbedding)>> {
        self.loaded.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn load(&self, preferred: Device) -> Result<(Device, TextEmbedding), EmbedError> {
        if !self.store.installed() {
            return Err(EmbedError::Missing);
        }
        with_fallback(preferred, |device| self.open(device)).map_err(|error| {
            // A file that no longer matches is discarded, so that it can be downloaded again.
            match self.store.verify() {
                Ok(()) => error,
                Err(_) => EmbedError::Corrupt,
            }
        })
    }

    fn open(&self, device: Device) -> Result<TextEmbedding, EmbedError> {
        let spec = self.store.spec();
        let read = |file: &ModelFile| std::fs::read(self.store.path(&file.path)).map_err(|error| failed(&error.kind()));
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
        let spec = self.store.spec();
        self.store.installed().then(|| Model {
            name: ModelName(spec.name.clone()),
            dimensions: spec.dimensions,
        })
    }

    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let mut slot = self.slot();
        let (device, mut model) = match slot.take() {
            Some(loaded) => loaded,
            None => self.load(self.preferred)?,
        };
        match model.embed(texts, Some(BATCH)) {
            Ok(vectors) => {
                *slot = Some((device, model));
                Ok(vectors)
            }
            // A graphics card can also fail while it runs, out of memory for one.
            Err(_) if device == Device::DirectMl => {
                drop(model);
                let (device, mut model) = self.load(Device::Cpu)?;
                let vectors = model.embed(texts, Some(BATCH)).map_err(|error| failed(&error))?;
                *slot = Some((device, model));
                Ok(vectors)
            }
            Err(error) => Err(failed(&error)),
        }
    }

    fn release(&self) {
        *self.slot() = None;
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
