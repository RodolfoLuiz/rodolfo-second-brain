use std::time::Duration;

use kernel::{SettingError, SettingStore};
use serde::{Deserialize, Serialize};

pub const DEFAULT_PROVIDER: &str = "claude-code";
pub const DEFAULT_MODEL: &str = "claude-sonnet-5-6";
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);
const TIMEOUTS: std::ops::RangeInclusive<u64> = 10..=3600;
const MAX_NAME: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    CardGeneration,
    ConceptExtraction,
}

impl TaskKind {
    fn key(self) -> &'static str {
        match self {
            Self::CardGeneration => "llm.cards",
            Self::ConceptExtraction => "llm.concepts",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    #[default]
    Medium,
    High,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderId(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskConfig {
    pub provider: ProviderId,
    pub model: String,
    pub effort: Effort,
    pub timeout: Duration,
}

impl Default for TaskConfig {
    fn default() -> Self {
        Self {
            provider: ProviderId(DEFAULT_PROVIDER.to_owned()),
            model: DEFAULT_MODEL.to_owned(),
            effort: Effort::default(),
            timeout: DEFAULT_TIMEOUT,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("o nome do provedor ou do modelo é inválido")]
    InvalidName,
    #[error("o tempo limite precisa ficar entre 10 segundos e 1 hora")]
    InvalidTimeout,
    #[error("a configuração de LLM gravada é ilegível")]
    Unreadable,
    #[error("{0}")]
    Store(#[from] SettingError),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    provider: ProviderId,
    model: String,
    effort: Effort,
    timeout_seconds: u64,
}

// Names end up as process arguments, so they cannot look like options.
fn name(text: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '/');
    !text.is_empty() && text.len() <= MAX_NAME && !text.starts_with('-') && text.chars().all(allowed)
}

impl TaskConfig {
    fn check(self) -> Result<Self, ConfigError> {
        if !name(&self.provider.0) || !name(&self.model) {
            return Err(ConfigError::InvalidName);
        }
        if !TIMEOUTS.contains(&self.timeout.as_secs()) {
            return Err(ConfigError::InvalidTimeout);
        }
        Ok(self)
    }
}

#[derive(Clone, Copy)]
pub struct LlmConfig<'a> {
    store: &'a dyn SettingStore,
}

impl<'a> LlmConfig<'a> {
    pub fn new(store: &'a dyn SettingStore) -> Self {
        Self { store }
    }

    pub fn get(&self, task: TaskKind) -> Result<TaskConfig, ConfigError> {
        let Some(text) = self.store.get(task.key())? else {
            return Ok(TaskConfig::default());
        };
        let stored: Stored = serde_json::from_str(&text).map_err(|_| ConfigError::Unreadable)?;
        TaskConfig {
            provider: stored.provider,
            model: stored.model,
            effort: stored.effort,
            timeout: Duration::from_secs(stored.timeout_seconds),
        }
        .check()
    }

    pub fn set(&self, task: TaskKind, config: TaskConfig) -> Result<(), ConfigError> {
        let config = config.check()?;
        let stored = Stored {
            provider: config.provider,
            model: config.model,
            effort: config.effort,
            timeout_seconds: config.timeout.as_secs(),
        };
        let text = serde_json::to_string(&stored).map_err(|_| ConfigError::Unreadable)?;
        Ok(self.store.set(task.key(), &text)?)
    }
}
