use kernel::Sha256;

use crate::Payload;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SnapshotError {
    #[error("o retrato do banco não passou na verificação de integridade")]
    Integrity,
    #[error("sem espaço em disco para preparar o backup")]
    Full,
    #[error("falha ao retratar o banco: {0}")]
    Failed(String),
}

pub trait Snapshot: Payload + Send {
    fn schema_version(&self) -> u32;
    fn blobs(&self) -> &[Sha256];
}

pub trait SnapshotSource: Send + Sync {
    fn snapshot(&self) -> Result<Box<dyn Snapshot>, SnapshotError>;
}
