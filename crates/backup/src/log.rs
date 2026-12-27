use time::OffsetDateTime;

use crate::{BackupId, Destination};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Interrupted,
    Cancelled,
    Snapshot,
    Blobs,
    Destination,
    Full,
    Verification,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunState {
    Running,
    Completed,
    Failed(Failure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub id: BackupId,
    pub destination: Destination,
    pub state: RunState,
    pub started_at: OffsetDateTime,
    pub finished_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("falha ao registrar o backup: {0}")]
pub struct LogError(pub String);

pub trait BackupLog: Send + Sync {
    fn begin(&self, id: BackupId, destination: Destination, at: OffsetDateTime) -> Result<(), LogError>;
    fn complete(&self, id: BackupId, at: OffsetDateTime) -> Result<(), LogError>;
    fn fail(&self, id: BackupId, failure: Failure, at: OffsetDateTime) -> Result<(), LogError>;
    fn interrupt_running(&self, destination: Destination, at: OffsetDateTime) -> Result<(), LogError>;
    fn last_completed(&self, destination: Destination) -> Result<Option<OffsetDateTime>, LogError>;
    fn runs(&self) -> Result<Vec<Run>, LogError>;
}
