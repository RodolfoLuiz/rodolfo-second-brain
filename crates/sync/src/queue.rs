use std::time::Duration;

use cards::{CardDraft, Shelf, Ticket};
use kernel::{JobId, Sha256, SourceRef, SpaceId, SyncItemId, SyncRunId};
use time::OffsetDateTime;

pub const MAX_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExcerptRef {
    pub source: SourceRef,
    pub hash: Sha256,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewItem {
    pub item: SyncItemId,
    pub job: JobId,
    pub excerpt: ExcerptRef,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Pending,
    Running,
    Done,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Quota,
    TimedOut,
    Unavailable,
    NotAuthenticated,
    UnknownProvider,
    InvalidResponse,
    TooLarge,
    OffSchema,
    Failed,
    SourceGone,
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release {
    Retry,
    Hold(Failure),
    Drop(Failure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub job: JobId,
    pub space: SpaceId,
    pub run: SyncRunId,
    pub item: SyncItemId,
    pub excerpt: ExcerptRef,
    pub attempt: u32,
}

impl Claim {
    pub fn ticket(&self) -> Ticket {
        Ticket {
            run: self.run,
            item: self.item,
            attempt: self.attempt,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub job: JobId,
    pub item: SyncItemId,
    pub excerpt: ExcerptRef,
    pub state: JobState,
    pub failure: Option<Failure>,
    pub attempts: u32,
    pub lease_until: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub id: SyncRunId,
    pub space: SpaceId,
    pub created_at: OffsetDateTime,
    pub tasks: Vec<Task>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum QueueError {
    #[error("a tarefa foi cancelada ou assumida por outro processo")]
    Lost,
    #[error("execução não encontrada neste estudo")]
    NotFound,
    #[error("já existe um registro com esse identificador")]
    DuplicateId,
    #[error("falha ao acessar a fila de tarefas: {0}")]
    Storage(String),
}

// Every method is atomic. Drafts staged by an attempt that does not finish are erased with it.
pub trait SyncRepository: Send + Sync {
    fn enqueue(
        &self,
        space: SpaceId,
        run: SyncRunId,
        items: &[NewItem],
        at: OffsetDateTime,
    ) -> Result<usize, QueueError>;
    fn processed(&self, space: SpaceId, excerpt: &ExcerptRef) -> Result<bool, QueueError>;
    fn done(&self, space: SpaceId) -> Result<Vec<ExcerptRef>, QueueError>;
    fn claim(
        &self,
        space: SpaceId,
        run: SyncRunId,
        now: OffsetDateTime,
        lease: Duration,
    ) -> Result<Option<Claim>, QueueError>;
    fn complete(
        &self,
        claim: &Claim,
        at: OffsetDateTime,
        decide: &mut dyn FnMut(&Shelf) -> Vec<CardDraft>,
    ) -> Result<(), QueueError>;
    fn release(&self, claim: &Claim, release: Release, at: OffsetDateTime) -> Result<(), QueueError>;
    fn hold(&self, space: SpaceId, run: SyncRunId, failure: Failure, at: OffsetDateTime) -> Result<(), QueueError>;
    fn cancel(&self, space: SpaceId, run: SyncRunId, at: OffsetDateTime) -> Result<(), QueueError>;
    fn resume(&self, space: SpaceId, run: SyncRunId, at: OffsetDateTime) -> Result<(), QueueError>;
    // Running tasks become pending. Only for the single app instance, before it starts a worker.
    fn recover(&self, at: OffsetDateTime) -> Result<usize, QueueError>;
    fn run(&self, space: SpaceId, run: SyncRunId) -> Result<Run, QueueError>;
    fn runs(&self, space: SpaceId) -> Result<Vec<SyncRunId>, QueueError>;
}
