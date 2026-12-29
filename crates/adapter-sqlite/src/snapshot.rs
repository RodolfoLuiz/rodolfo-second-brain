use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use backup::{Payload, ReadFailed, Snapshot, SnapshotError, SnapshotSource};
use kernel::Sha256;
use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, ErrorCode, OpenFlags};

use crate::database::user_version;
use crate::sync_repository::hold_unfinished;
use crate::{SCHEMA_VERSION, extension};

pub const BLOB_COLUMNS: [(&str, &str); 5] = [
    ("attachment", "sha256"),
    ("book", "sha256"),
    ("book", "cover_sha256"),
    ("card_image", "sha256"),
    ("draft_image", "sha256"),
];
// Hash columns that point at a book, already listed above.
pub const BLOB_REFERENCES: [(&str, &str); 3] = [
    ("annotation", "book_sha256"),
    ("class_book", "book_sha256"),
    ("study_book", "book_sha256"),
];

pub const CONTENT_HASHES: [(&str, &str); 4] = [
    ("card_draft", "content_sha256"),
    ("chunk", "content_sha256"),
    ("project_note", "content_sha256"),
    ("sync_item", "content_sha256"),
];

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct SqliteSnapshots {
    database: PathBuf,
    scratch: PathBuf,
}

impl SqliteSnapshots {
    pub fn new(database: PathBuf, scratch: PathBuf) -> Self {
        Self { database, scratch }
    }
}

struct Directory(PathBuf);

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// Field order matters: the file must be closed before its directory is removed.
struct Copy {
    file: Mutex<File>,
    size: u64,
    blobs: Vec<Sha256>,
    _directory: Directory,
}

impl Payload for Copy {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ReadFailed> {
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        file.seek(SeekFrom::Start(offset))
            .and_then(|_| file.read(buffer))
            .map_err(|error| ReadFailed(error.kind().to_string()))
    }
}

impl Snapshot for Copy {
    fn schema_version(&self) -> u32 {
        SCHEMA_VERSION
    }

    fn blobs(&self) -> &[Sha256] {
        &self.blobs
    }
}

impl SnapshotSource for SqliteSnapshots {
    fn snapshot(&self) -> Result<Box<dyn Snapshot>, SnapshotError> {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory = self.scratch.join(format!("{}-{sequence}", std::process::id()));
        fs::create_dir_all(&self.scratch).map_err(io_failed)?;
        fs::create_dir(&directory).map_err(io_failed)?;
        let directory = Directory(directory);
        let path = directory.0.join("database.db");
        let blobs = copy(&self.database, &path)?;
        let file = File::open(&path).map_err(io_failed)?;
        let size = file.metadata().map_err(io_failed)?.len();
        Ok(Box::new(Copy {
            file: Mutex::new(file),
            size,
            blobs,
            _directory: directory,
        }))
    }
}

fn copy(from: &Path, to: &Path) -> Result<Vec<Sha256>, SnapshotError> {
    extension::register();
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let source = Connection::open_with_flags(from, flags).map_err(failed)?;
    source.busy_timeout(BUSY_TIMEOUT).map_err(failed)?;
    if user_version(&source).map_err(failed)? != i64::from(SCHEMA_VERSION) {
        return Err(SnapshotError::Failed("versão inesperada do banco".to_owned()));
    }
    let mut target = Connection::open(to).map_err(failed)?;
    {
        let backup = Backup::new(&source, &mut target).map_err(failed)?;
        // All pages in one step: in WAL mode writers carry on and the copy never restarts.
        if backup.step(-1).map_err(failed)? != StepResult::Done {
            return Err(SnapshotError::Failed("o banco ficou ocupado".to_owned()));
        }
    }
    let journal: String = target
        .query_row("PRAGMA journal_mode = DELETE", [], |row| row.get(0))
        .map_err(failed)?;
    if journal != "delete" {
        return Err(SnapshotError::Failed("o retrato não virou um arquivo único".to_owned()));
    }
    // A restored app must not believe in runs its destination may not have.
    target.execute("DELETE FROM backup_run", []).map_err(failed)?;
    hold_unfinished(&target).map_err(failed)?;
    if !sound(&target).map_err(failed)? {
        return Err(SnapshotError::Integrity);
    }
    cited(&target).map_err(failed)?.ok_or(SnapshotError::Integrity)
}

pub(crate) fn sound(connection: &Connection) -> rusqlite::Result<bool> {
    let report: String = connection.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    let orphans = connection.prepare("PRAGMA foreign_key_check")?.exists([])?;
    Ok(report == "ok" && !orphans)
}

pub(crate) fn cited(connection: &Connection) -> rusqlite::Result<Option<Vec<Sha256>>> {
    let mut hashes = Vec::new();
    for (table, column) in BLOB_COLUMNS {
        if !connection.table_exists(None, table)? {
            continue;
        }
        let sql = format!("SELECT {column} FROM {table} WHERE {column} IS NOT NULL");
        let mut statement = connection.prepare(&sql)?;
        for text in statement.query_map([], |row| row.get::<_, String>(0))? {
            let Ok(hash) = text?.parse() else {
                return Ok(None);
            };
            hashes.push(hash);
        }
    }
    hashes.sort();
    hashes.dedup();
    Ok(Some(hashes))
}

fn failed(error: rusqlite::Error) -> SnapshotError {
    match error.sqlite_error_code() {
        Some(ErrorCode::DiskFull) => SnapshotError::Full,
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => SnapshotError::Integrity,
        _ => SnapshotError::Failed(error.to_string()),
    }
}

fn io_failed(error: io::Error) -> SnapshotError {
    match error.kind() {
        io::ErrorKind::StorageFull => SnapshotError::Full,
        kind => SnapshotError::Failed(kind.to_string()),
    }
}
