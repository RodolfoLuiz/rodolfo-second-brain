use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use backup::{BackupId, BackupStore, Destination, Object, ObjectInfo, Payload, StoreError, StoreLock};
use kernel::Sha256;
use sha2::Digest;

pub const BACKUP_DIRECTORY: &str = "rodolfo-second-brain-backup";

const BLOBS: &str = "blobs";
const BACKUPS: &str = "backups";
const DATABASE: &str = "database.db";
const INTENT: &str = "intent.json";
const MANIFEST: &str = "manifest.json";
const PARTIAL: &str = "partial";
const CHUNK: usize = 1 << 20;
const DEVICE_NOT_READY: i32 = 21;

#[derive(Debug, Clone)]
pub struct FolderStore {
    chosen: PathBuf,
}

struct Held(#[allow(dead_code)] File);

impl StoreLock for Held {}

impl FolderStore {
    pub fn new(chosen: PathBuf) -> Self {
        Self { chosen }
    }

    // The chosen folder is never created: it may be a drive that was unplugged.
    fn base(&self) -> Result<PathBuf, StoreError> {
        match fs::metadata(&self.chosen) {
            Ok(found) if found.is_dir() => Ok(self.chosen.join(BACKUP_DIRECTORY)),
            Ok(_) => Err(StoreError::Unavailable),
            Err(error) if error.kind() == ErrorKind::PermissionDenied => Err(StoreError::Denied),
            Err(_) => Err(StoreError::Unavailable),
        }
    }

    fn path(&self, object: Object) -> Result<PathBuf, StoreError> {
        let base = self.base()?;
        let backup = |id: BackupId, name| base.join(BACKUPS).join(id.to_string()).join(name);
        Ok(match object {
            Object::Blob(hash) => base.join(BLOBS).join(hash.to_string()),
            Object::Database(id) => backup(id, DATABASE),
            Object::Intent(id) => backup(id, INTENT),
            Object::Manifest(id) => backup(id, MANIFEST),
        })
    }

    fn directory(&self, path: &Path) -> Result<(), StoreError> {
        let base = self.base()?;
        let mut missing: Vec<&Path> = path.ancestors().take_while(|one| one.starts_with(&base)).collect();
        missing.reverse();
        for one in missing {
            match fs::create_dir(one) {
                Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(failed(&error)),
                _ => {}
            }
        }
        Ok(())
    }
}

impl BackupStore for FolderStore {
    fn destination(&self) -> Destination {
        Destination::Folder
    }

    fn lock(&self) -> Result<Box<dyn StoreLock>, StoreError> {
        let base = self.base()?;
        self.directory(&base)?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(base.join(".lock"))
            .map_err(|error| failed(&error))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(StoreError::Busy),
            Err(TryLockError::Error(error)) => return Err(failed(&error)),
        }
        // Holding the lock, no other writer owns a partial file.
        let folders = std::iter::once(base.join(BLOBS)).chain(entries(&base.join(BACKUPS))?);
        for folder in folders {
            for path in entries(&folder)? {
                if path.extension().is_some_and(|extension| extension == PARTIAL) {
                    let _ = fs::remove_file(path);
                }
            }
        }
        Ok(Box::new(Held(file)))
    }

    fn list(&self) -> Result<Vec<Object>, StoreError> {
        let base = self.base()?;
        let mut found = Vec::new();
        for path in entries(&base.join(BLOBS))? {
            let name = name(&path);
            let hash = name.parse::<Sha256>().ok().filter(|hash| hash.to_string() == name);
            found.extend(hash.map(Object::Blob));
        }
        for folder in entries(&base.join(BACKUPS))? {
            let Ok(id) = name(&folder).parse::<BackupId>() else {
                continue;
            };
            for path in entries(&folder)? {
                found.extend(match name(&path) {
                    DATABASE => Some(Object::Database(id)),
                    INTENT => Some(Object::Intent(id)),
                    MANIFEST => Some(Object::Manifest(id)),
                    _ => None,
                });
            }
        }
        Ok(found)
    }

    fn size(&self, object: Object) -> Result<Option<u64>, StoreError> {
        match fs::metadata(self.path(object)?) {
            Ok(found) => Ok(Some(found.len())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(failed(&error)),
        }
    }

    fn info(&self, object: Object) -> Result<Option<ObjectInfo>, StoreError> {
        let mut file = match File::open(self.path(object)?) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(failed(&error)),
        };
        let mut hasher = sha2::Sha256::new();
        let mut buffer = vec![0; CHUNK];
        let mut size = 0;
        loop {
            let count = file.read(&mut buffer).map_err(|error| failed(&error))?;
            if count == 0 {
                break;
            }
            hasher.update(&buffer[..count]);
            size += count as u64;
        }
        Ok(Some(ObjectInfo {
            size,
            sha256: Sha256::from_bytes(hasher.finalize().into()),
        }))
    }

    fn put(&self, object: Object, payload: &dyn Payload) -> Result<(), StoreError> {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let path = self.path(object)?;
        if let Some(parent) = path.parent() {
            self.directory(parent)?;
        }
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary = path.with_file_name(format!("{}.{}.{sequence}.{PARTIAL}", name(&path), std::process::id()));
        let written =
            write(&temporary, payload).and_then(|()| fs::rename(&temporary, &path).map_err(|error| failed(&error)));
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        written
    }

    fn read(&self, object: Object, offset: u64, buffer: &mut [u8]) -> Result<usize, StoreError> {
        let mut file = File::open(self.path(object)?).map_err(|error| match error.kind() {
            ErrorKind::NotFound => StoreError::Missing,
            _ => failed(&error),
        })?;
        file.seek(SeekFrom::Start(offset))
            .and_then(|_| file.read(buffer))
            .map_err(|error| failed(&error))
    }

    fn remove(&self, object: Object) -> Result<(), StoreError> {
        let path = self.path(object)?;
        match fs::remove_file(&path) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(failed(&error)),
            _ => {}
        }
        if let (false, Some(parent)) = (matches!(object, Object::Blob(_)), path.parent()) {
            // Only succeeds once the folder of the backup is empty.
            let _ = fs::remove_dir(parent);
        }
        Ok(())
    }
}

fn write(path: &Path, payload: &dyn Payload) -> Result<(), StoreError> {
    let mut file = File::create_new(path).map_err(|error| failed(&error))?;
    let mut buffer = vec![0; CHUNK];
    let mut offset = 0;
    while offset < payload.size() {
        let count = payload
            .read_at(offset, &mut buffer)
            .map_err(|error| StoreError::Failed(error.0))?;
        if count == 0 {
            return Err(StoreError::Failed("conteúdo menor que o informado".to_owned()));
        }
        file.write_all(&buffer[..count]).map_err(|error| failed(&error))?;
        offset += count as u64;
    }
    file.sync_all().map_err(|error| failed(&error))
}

fn entries(directory: &Path) -> Result<Vec<PathBuf>, StoreError> {
    let found = match fs::read_dir(directory) {
        Ok(found) => found,
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return Ok(Vec::new()),
        Err(error) => return Err(failed(&error)),
    };
    found
        .map(|entry| entry.map(|entry| entry.path()).map_err(|error| failed(&error)))
        .collect()
}

fn name(path: &Path) -> &str {
    path.file_name().and_then(|name| name.to_str()).unwrap_or_default()
}

// Messages carry the kind of failure only, never a path chosen by the user.
fn failed(error: &io::Error) -> StoreError {
    if error.raw_os_error() == Some(DEVICE_NOT_READY) {
        return StoreError::Unavailable;
    }
    match error.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::FileTooLarge => StoreError::Full,
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => StoreError::Denied,
        ErrorKind::Interrupted | ErrorKind::TimedOut | ErrorKind::ResourceBusy => StoreError::Transient,
        ErrorKind::NetworkDown | ErrorKind::NetworkUnreachable | ErrorKind::StaleNetworkFileHandle => {
            StoreError::Unavailable
        }
        kind => StoreError::Failed(kind.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, ErrorKind};

    use backup::StoreError;

    use super::failed;

    #[test]
    fn disco_cheio_e_somente_leitura_viram_erros_proprios() {
        let found = |kind: ErrorKind| failed(&io::Error::from(kind));

        assert_eq!(found(ErrorKind::StorageFull), StoreError::Full);
        assert_eq!(found(ErrorKind::QuotaExceeded), StoreError::Full);
        assert_eq!(found(ErrorKind::ReadOnlyFilesystem), StoreError::Denied);
        assert_eq!(failed(&io::Error::from_raw_os_error(112)), StoreError::Full);
        assert_eq!(failed(&io::Error::from_raw_os_error(21)), StoreError::Unavailable);
    }
}
