use std::fmt;

use time::{OffsetDateTime, UtcOffset};

use crate::Sha256;

pub trait Clock: Send + Sync {
    fn now_utc(&self) -> OffsetDateTime;
    fn local_offset(&self, at: OffsetDateTime) -> UtcOffset;
}

#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("o cofre de credenciais falhou: {0}")]
pub struct SecretError(pub String);

pub trait SecretStore: Send + Sync {
    fn set(&self, key: &str, secret: &Secret) -> Result<(), SecretError>;
    fn get(&self, key: &str) -> Result<Option<Secret>, SecretError>;
    fn delete(&self, key: &str) -> Result<(), SecretError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BlobError {
    #[error("arquivo não encontrado no armazenamento")]
    NotFound,
    #[error("o arquivo armazenado está corrompido")]
    Corrupt,
    #[error("falha no armazenamento de arquivos: {0}")]
    Storage(String),
}

pub trait BlobStore: Send + Sync {
    fn put(&self, bytes: &[u8]) -> Result<Sha256, BlobError>;
    fn get(&self, hash: Sha256) -> Result<Vec<u8>, BlobError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("falha ao acessar as configurações: {0}")]
pub struct SettingError(pub String);

pub trait SettingStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>, SettingError>;
    fn set(&self, key: &str, value: &str) -> Result<(), SettingError>;
}
