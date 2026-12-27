use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use kernel::{BlobError, BlobStore, Sha256};
use sha2::Digest;

#[derive(Debug, Default)]
pub struct InMemoryBlobs {
    blobs: Mutex<BTreeMap<Sha256, Vec<u8>>>,
}

impl InMemoryBlobs {
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<Sha256, Vec<u8>>> {
        self.blobs.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl BlobStore for InMemoryBlobs {
    fn put(&self, bytes: &[u8]) -> Result<Sha256, BlobError> {
        let hash = Sha256::from_bytes(sha2::Sha256::digest(bytes).into());
        self.lock().entry(hash).or_insert_with(|| bytes.to_vec());
        Ok(hash)
    }

    fn get(&self, hash: Sha256) -> Result<Vec<u8>, BlobError> {
        self.lock().get(&hash).cloned().ok_or(BlobError::NotFound)
    }
}
