use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cards::Guidelines;
use kernel::{Sha256, SourceRef, SpaceId, SyncItemId, SyncRunId};

use crate::TaskConfig;

#[derive(Clone, PartialEq, Eq)]
pub struct UntrustedText(String);

impl UntrustedText {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    pub fn as_data(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for UntrustedText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("UntrustedText(***)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Excerpt {
    pub source: SourceRef,
    pub hash: Sha256,
    pub text: UntrustedText,
}

#[derive(Debug, Clone)]
pub struct CardTask {
    pub space: SpaceId,
    pub run: SyncRunId,
    pub item: SyncItemId,
    pub attempt: u32,
    pub excerpt: Excerpt,
    pub guidelines: Guidelines,
    pub config: TaskConfig,
}

#[derive(Debug, Clone)]
pub struct ConceptTask {
    pub space: SpaceId,
    pub excerpt: Excerpt,
    pub config: TaskConfig,
}

#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}
