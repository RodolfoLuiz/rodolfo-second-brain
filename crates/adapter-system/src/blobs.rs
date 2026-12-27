use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kernel::{BlobError, BlobStore, Sha256};
use sha2::Digest;

#[derive(Debug, Clone)]
pub struct FsBlobStore {
    directory: PathBuf,
}

impl FsBlobStore {
    pub fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    fn path(&self, hash: Sha256) -> PathBuf {
        self.directory.join(hash.to_string())
    }
}

impl BlobStore for FsBlobStore {
    fn put(&self, bytes: &[u8]) -> Result<Sha256, BlobError> {
        let hash = digest(bytes);
        if self.get(hash).is_ok() {
            return Ok(hash);
        }
        fs::create_dir_all(&self.directory).map_err(storage)?;
        match replace(&self.path(hash), bytes) {
            Ok(()) => Ok(hash),
            // Another writer of the same content may have won the race for the final name.
            Err(error) => self.get(hash).map(|_| hash).map_err(|_| storage(error)),
        }
    }

    fn get(&self, hash: Sha256) -> Result<Vec<u8>, BlobError> {
        let bytes = fs::read(self.path(hash)).map_err(|error| match error.kind() {
            ErrorKind::NotFound => BlobError::NotFound,
            _ => storage(error),
        })?;
        (digest(&bytes) == hash).then_some(bytes).ok_or(BlobError::Corrupt)
    }
}

fn digest(bytes: &[u8]) -> Sha256 {
    Sha256::from_bytes(sha2::Sha256::digest(bytes).into())
}

fn storage(error: io::Error) -> BlobError {
    BlobError::Storage(error.to_string())
}

// The final name only ever holds complete content.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_file_name(format!(".{}.{sequence}.tmp", std::process::id()));
    let written = File::create_new(&temporary)
        .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
        .and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}
