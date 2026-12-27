mod brain_index;
mod check;
mod config;
mod decode;
mod excerpt;
mod handoff;
mod library;
mod provider;
mod queue;
mod synchronizer;
mod task;
mod worker;

pub use brain_index::{BrainIndex, EMBED_BATCH, IndexingError, embed_pending, note_fingerprint};
pub use check::{ProviderCheck, ProviderStatus};
pub use config::{
    ConfigError, DEFAULT_MODEL, DEFAULT_PROVIDER, DEFAULT_TIMEOUT, Effort, LlmConfig, ProviderId, TaskConfig, TaskKind,
};
pub use decode::{
    Concept, MAX_CONCEPT_CHARS, MAX_CONCEPTS, MAX_GENERATED_CARDS, MAX_RESPONSE_BYTES, decode_cards, decode_concepts,
};
pub use excerpt::{
    Chunk, EXCERPT_LIMIT_CHARS, EXCERPT_MIN_CHARS, EXCERPT_TARGET_CHARS, MAX_BLOCK_CHARS, Split, find_excerpt, split,
};
pub use handoff::{RECEIPT_VARIABLE, TASK_VARIABLE, TaskEnvelope};
pub use library::{Library, Listed, SyncKind};
pub use provider::{CardGenerator, CardOutput, ConceptExtractor, ProviderError, Providers, UnknownProvider};
pub use queue::{
    Claim, ExcerptRef, Failure, JobState, MAX_ATTEMPTS, NewItem, QueueError, Release, Run, SyncRepository, Task,
};
pub use synchronizer::{Brain, BrainError, Change, Item, NoBrain, Preview, Progress, SyncPorts, Synchronizer};
pub use task::{CancelToken, CardTask, ConceptTask, Excerpt, UntrustedText};
pub use worker::{ExcerptError, ExcerptSource, LEASE_MARGIN, Step, SyncError, Worker, WorkerPorts};
