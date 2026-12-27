use std::collections::BTreeSet;

use kernel::{BlobError, BlobStore, Clock, IdGenerator, Sha256};
use time::{Duration, OffsetDateTime};

use crate::catalog::read_object;
use crate::{
    BackupId, BackupLog, BackupStore, Failure, FileEntry, LogError, Manifest, Object, ObjectInfo, Payload,
    SnapshotError, SnapshotSource, State, StoreError, catalog, digest, expired, removable_blobs,
};

pub const STALE_AFTER: Duration = Duration::days(7);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobProblem {
    Missing(Sha256),
    Corrupt(Sha256),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BackupError {
    #[error("{0}")]
    Store(#[from] StoreError),
    #[error("{0}")]
    Snapshot(#[from] SnapshotError),
    #[error("{} arquivo(s) de livro ou imagem estão ausentes ou corrompidos; o backup não foi concluído", .0.len())]
    Blobs(Vec<BlobProblem>),
    #[error("falha ao ler os arquivos locais: {0}")]
    Local(String),
    #[error("o que chegou ao destino difere do que foi enviado; o backup não foi concluído")]
    Verification,
    #[error("backup cancelado")]
    Cancelled,
    #[error("{0}")]
    Log(#[from] LogError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completed {
    pub id: BackupId,
    pub created_at: OffsetDateTime,
    pub uploaded_blobs: usize,
    pub removed: Vec<BackupId>,
    pub removed_blobs: usize,
    pub unreadable: usize,
    pub cleanup_error: Option<StoreError>,
    pub log_error: Option<LogError>,
}

#[derive(Clone, Copy)]
pub struct Ports<'a> {
    pub source: &'a dyn SnapshotSource,
    pub blobs: &'a dyn BlobStore,
    pub store: &'a dyn BackupStore,
    pub log: &'a dyn BackupLog,
    pub clock: &'a dyn Clock,
    pub ids: &'a dyn IdGenerator,
}

#[derive(Clone, Copy)]
pub struct Backups<'a> {
    ports: Ports<'a>,
    app_version: &'a str,
}

impl<'a> Backups<'a> {
    pub fn new(ports: Ports<'a>, app_version: &'a str) -> Self {
        Self { ports, app_version }
    }

    // Cleanup only happens after a backup has been verified, and its failures do not undo it.
    pub fn run(&self, cancelled: &dyn Fn() -> bool) -> Result<Completed, BackupError> {
        let _lock = self.ports.store.lock()?;
        let id = BackupId::from(self.ports.ids.next_id());
        let destination = self.ports.store.destination();
        let started = self.ports.clock.now_utc();
        self.ports.log.interrupt_running(destination, started)?;
        self.ports.log.begin(id, destination, started)?;
        let uploaded_blobs = match self.send(id, started, cancelled) {
            Ok(uploaded) => uploaded,
            Err(error) => {
                let error = match error {
                    BackupError::Store(_) if cancelled() => BackupError::Cancelled,
                    error => error,
                };
                self.discard(id);
                let _ = self.ports.log.fail(id, failure(&error), self.ports.clock.now_utc());
                return Err(error);
            }
        };
        let mut completed = Completed {
            id,
            created_at: started,
            uploaded_blobs,
            removed: Vec::new(),
            removed_blobs: 0,
            unreadable: 0,
            cleanup_error: None,
            log_error: self.ports.log.complete(id, self.ports.clock.now_utc()).err(),
        };
        completed.cleanup_error = self.prune(&mut completed).err();
        Ok(completed)
    }

    fn send(&self, id: BackupId, at: OffsetDateTime, cancelled: &dyn Fn() -> bool) -> Result<usize, BackupError> {
        let proceed = || (!cancelled()).then_some(()).ok_or(BackupError::Cancelled);
        let snapshot = self.ports.source.snapshot()?;
        proceed()?;
        let database: &dyn Payload = &*snapshot;
        let database_entry = entry(database)?;

        let mut blobs = Vec::new();
        let mut problems = Vec::new();
        for hash in snapshot.blobs().iter().copied().collect::<BTreeSet<_>>() {
            proceed()?;
            match self.ports.blobs.get(hash) {
                Ok(bytes) => blobs.push(FileEntry {
                    sha256: hash,
                    size: bytes.len() as u64,
                }),
                Err(BlobError::NotFound) => problems.push(BlobProblem::Missing(hash)),
                Err(BlobError::Corrupt) => problems.push(BlobProblem::Corrupt(hash)),
                Err(BlobError::Storage(cause)) => return Err(BackupError::Local(cause)),
            }
        }
        if !problems.is_empty() {
            return Err(BackupError::Blobs(problems));
        }

        let manifest = Manifest {
            app_version: self.app_version.to_owned(),
            schema_version: snapshot.schema_version(),
            created_at: at,
            database: database_entry,
            blobs,
        };
        let encoded = manifest.encode();
        self.put_text(Object::Intent(id), &encoded)?;
        let mut uploaded = 0;
        for blob in &manifest.blobs {
            proceed()?;
            let object = Object::Blob(blob.sha256);
            if self.ports.store.info(object)? == Some(reported(*blob)) {
                continue;
            }
            let bytes = self.ports.blobs.get(blob.sha256);
            let bytes = bytes.map_err(|error| BackupError::Local(error.to_string()))?;
            self.put(object, &bytes, *blob)?;
            uploaded += 1;
        }
        proceed()?;
        self.put(Object::Database(id), database, manifest.database)?;
        proceed()?;
        self.put_text(Object::Manifest(id), &encoded)?;
        let _ = self.ports.store.remove(Object::Intent(id));
        Ok(uploaded)
    }

    fn put(&self, object: Object, payload: &dyn Payload, expected: FileEntry) -> Result<(), BackupError> {
        self.ports.store.put(object, payload)?;
        let found = self.ports.store.info(object)?;
        (found == Some(reported(expected)))
            .then_some(())
            .ok_or(BackupError::Verification)
    }

    fn put_text(&self, object: Object, bytes: &Vec<u8>) -> Result<(), BackupError> {
        self.ports.store.put(object, bytes)?;
        let size = self.ports.store.size(object)?;
        let intact =
            size == Some(bytes.len() as u64) && read_object(self.ports.store, object, bytes.len() as u64)? == *bytes;
        intact.then_some(()).ok_or(BackupError::Verification)
    }

    fn discard(&self, id: BackupId) {
        for object in [Object::Manifest(id), Object::Database(id), Object::Intent(id)] {
            let _ = self.ports.store.remove(object);
        }
    }

    fn prune(&self, completed: &mut Completed) -> Result<(), StoreError> {
        let store = self.ports.store;
        let entries = catalog(store)?;
        let finished: Vec<_> = entries
            .iter()
            .filter_map(|entry| match &entry.state {
                State::Complete(manifest) => Some((entry.id, manifest.created_at)),
                _ => None,
            })
            .collect();
        let expired = expired(&finished, completed.id);
        let now = self.ports.clock.now_utc();
        let abandoned = entries.iter().filter_map(|entry| match &entry.state {
            State::Incomplete(manifest) if now - manifest.created_at > STALE_AFTER => Some(entry.id),
            _ => None,
        });
        for id in abandoned.chain(expired.iter().copied()) {
            // The database goes first, so a half removed backup no longer counts as complete.
            for object in [Object::Database(id), Object::Manifest(id), Object::Intent(id)] {
                store.remove(object)?;
            }
            if expired.contains(&id) {
                completed.removed.push(id);
            }
        }

        let remaining: Vec<_> = catalog(store)?.iter().map(|entry| entry.state.cited()).collect();
        completed.unreadable = remaining.iter().filter(|cited| cited.is_none()).count();
        let kept: Vec<_> = remaining.iter().map(Option::as_ref).collect();
        let stored = store
            .list()?
            .into_iter()
            .filter_map(|object| match object {
                Object::Blob(hash) => Some(hash),
                _ => None,
            })
            .collect();
        for hash in removable_blobs(&stored, &kept) {
            store.remove(Object::Blob(hash))?;
            completed.removed_blobs += 1;
        }
        Ok(())
    }
}

fn entry(payload: &dyn Payload) -> Result<FileEntry, BackupError> {
    let sha256 = digest(payload).map_err(|error| BackupError::Local(error.0))?;
    Ok(FileEntry {
        sha256,
        size: payload.size(),
    })
}

fn reported(file: FileEntry) -> ObjectInfo {
    ObjectInfo {
        size: file.size,
        sha256: file.sha256,
    }
}

fn failure(error: &BackupError) -> Failure {
    match error {
        BackupError::Cancelled => Failure::Cancelled,
        BackupError::Snapshot(_) | BackupError::Log(_) => Failure::Snapshot,
        BackupError::Blobs(_) | BackupError::Local(_) => Failure::Blobs,
        BackupError::Verification | BackupError::Store(StoreError::Mismatch) => Failure::Verification,
        BackupError::Store(StoreError::Full) => Failure::Full,
        BackupError::Store(_) => Failure::Destination,
    }
}
