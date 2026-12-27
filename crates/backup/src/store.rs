use kernel::Sha256;

use crate::{BackupId, Payload};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Object {
    Blob(Sha256),
    Database(BackupId),
    Intent(BackupId),
    Manifest(BackupId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectInfo {
    pub size: u64,
    pub sha256: Sha256,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    Folder,
    Drive,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    #[error("o destino do backup não está disponível")]
    Unavailable,
    #[error("o destino do backup está sem espaço")]
    Full,
    #[error("o destino do backup não permite gravar ou ler")]
    Denied,
    #[error("falha temporária no destino do backup")]
    Transient,
    #[error("outro backup está usando este destino")]
    Busy,
    #[error("a conexão do destino do backup expirou ou foi revogada; reconecte a conta")]
    Disconnected,
    #[error("o que chegou ao destino difere do que foi enviado; o backup não foi concluído")]
    Mismatch,
    #[error("o arquivo não existe no destino do backup")]
    Missing,
    #[error("falha no destino do backup: {0}")]
    Failed(String),
}

impl StoreError {
    pub fn retryable(&self) -> bool {
        matches!(self, Self::Unavailable | Self::Transient | Self::Busy | Self::Mismatch)
    }
}

pub trait StoreLock: Send {}

pub trait BackupStore: Send + Sync {
    fn destination(&self) -> Destination;
    fn lock(&self) -> Result<Box<dyn StoreLock>, StoreError>;
    fn list(&self) -> Result<Vec<Object>, StoreError>;
    fn size(&self, object: Object) -> Result<Option<u64>, StoreError>;
    // Size and hash as the destination itself reports them, used to verify what was sent.
    fn info(&self, object: Object) -> Result<Option<ObjectInfo>, StoreError>;
    // Never leaves a partial object under its final name; a retry may resume.
    fn put(&self, object: Object, payload: &dyn Payload) -> Result<(), StoreError>;
    fn read(&self, object: Object, offset: u64, buffer: &mut [u8]) -> Result<usize, StoreError>;
    fn remove(&self, object: Object) -> Result<(), StoreError>;
}
