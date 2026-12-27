use std::fmt;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use backup::{AreaError, BackupId, Item, Payload, ReadFailed, RestoreArea, Staging};

use crate::blobs::replace;

const DATA: &str = "data";
const DATABASE: &str = "brain.db";
const BLOBS: &str = "blobs";
const PREVIOUS: &str = "previous";
const RESTORE: &str = "restore";
const SCRATCH: &str = "scratch";
const JOURNAL: &str = "restore.journal";
const CHUNK: usize = 1 << 20;
const ATTEMPTS: u32 = 20;
const PAUSE: Duration = Duration::from_millis(50);
const SHARING_VIOLATION: i32 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Staged,
    Journaled,
    OldMoved,
    NewMoved,
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    Nothing,
    Undone,
    Finished,
}

type Interrupt = Arc<dyn Fn(Step) -> bool + Send + Sync>;

#[derive(Clone)]
pub struct DataRoot {
    root: PathBuf,
    interrupt: Option<Interrupt>,
}

impl fmt::Debug for DataRoot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DataRoot")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Restore,
    Previous,
}

#[derive(Debug, Clone, Copy)]
struct Exchange {
    source: Source,
    incoming: BackupId,
    outgoing: Option<BackupId>,
}

impl Exchange {
    fn encode(self) -> String {
        let source = match self.source {
            Source::Restore => "restore",
            Source::Previous => "previous",
        };
        let outgoing = self.outgoing.map_or("-".to_owned(), |id| id.to_string());
        format!("{source} {} {outgoing}\n", self.incoming)
    }

    fn decode(text: &str) -> Option<Self> {
        let mut parts = text.strip_suffix('\n')?.split(' ');
        let source = match parts.next()? {
            "restore" => Source::Restore,
            "previous" => Source::Previous,
            _ => return None,
        };
        let incoming = parts.next()?.parse().ok()?;
        let outgoing = match parts.next()? {
            "-" => None,
            id => Some(id.parse().ok()?),
        };
        parts.next().is_none().then_some(Self {
            source,
            incoming,
            outgoing,
        })
    }
}

impl DataRoot {
    pub fn new(root: PathBuf) -> Self {
        Self { root, interrupt: None }
    }

    // Fault injection: returning true abandons the exchange there, as a crash would.
    pub fn with_interrupt(root: PathBuf, interrupt: Interrupt) -> Self {
        Self {
            root,
            interrupt: Some(interrupt),
        }
    }

    pub fn data(&self) -> PathBuf {
        self.root.join(DATA)
    }

    pub fn database(&self) -> PathBuf {
        self.data().join(DATABASE)
    }

    pub fn blobs(&self) -> PathBuf {
        self.data().join(BLOBS)
    }

    pub fn scratch(&self) -> PathBuf {
        self.root.join(SCRATCH)
    }

    fn journal(&self) -> PathBuf {
        self.root.join(JOURNAL)
    }

    fn kept(&self, id: BackupId) -> PathBuf {
        self.root.join(PREVIOUS).join(id.to_string())
    }

    fn staged(&self, id: BackupId) -> PathBuf {
        self.root.join(RESTORE).join(id.to_string())
    }

    fn incoming(&self, exchange: Exchange) -> PathBuf {
        match exchange.source {
            Source::Restore => self.staged(exchange.incoming).join(DATA),
            Source::Previous => self.kept(exchange.incoming),
        }
    }

    pub fn exchange_pending(&self) -> bool {
        self.journal().exists()
    }

    pub fn previous(&self) -> Result<Vec<BackupId>, AreaError> {
        let entries = match fs::read_dir(self.root.join(PREVIOUS)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(failed(&error)),
        };
        let mut found = Vec::new();
        for entry in entries {
            let name = entry.map_err(|error| failed(&error))?.file_name();
            found.extend(name.to_str().and_then(|name| name.parse::<BackupId>().ok()));
        }
        found.sort();
        found.reverse();
        Ok(found)
    }

    // The database must be closed. The data replaced is kept under `keep_as`.
    pub fn revert(&self, previous: BackupId, keep_as: BackupId) -> Result<Option<BackupId>, AreaError> {
        if !self.kept(previous).is_dir() || self.kept(keep_as).exists() {
            return Err(AreaError::Unexpected);
        }
        self.exchange(Exchange {
            source: Source::Previous,
            incoming: previous,
            outgoing: self.data().is_dir().then_some(keep_as),
        })
    }

    fn reached(&self, step: Step) -> Result<(), AreaError> {
        match &self.interrupt {
            Some(interrupt) if interrupt(step) => Err(AreaError::Interrupted),
            _ => Ok(()),
        }
    }

    fn exchange(&self, exchange: Exchange) -> Result<Option<BackupId>, AreaError> {
        if self.journal().exists() {
            return Err(AreaError::Unexpected);
        }
        self.reached(Step::Staged)?;
        replace(&self.journal(), exchange.encode().as_bytes()).map_err(|error| failed(&error))?;
        self.reached(Step::Journaled)?;
        let data = self.data();
        let kept = exchange.outgoing.map(|id| self.kept(id));
        if let Some(kept) = &kept {
            // Fails while any process holds the database open, before anything has moved.
            let moved = fs::create_dir_all(self.root.join(PREVIOUS))
                .map_err(|error| failed(&error))
                .and_then(|()| rename(&data, kept));
            if let Err(error) = moved {
                self.clear_journal()?;
                return Err(error);
            }
        }
        self.reached(Step::OldMoved)?;
        if let Err(error) = rename(&self.incoming(exchange), &data) {
            let restored = kept.as_ref().is_none_or(|kept| rename(kept, &data).is_ok());
            if restored {
                self.clear_journal()?;
            }
            return Err(error);
        }
        self.reached(Step::NewMoved)?;
        self.clear_journal()?;
        self.reached(Step::Finished)?;
        Ok(exchange.outgoing)
    }

    fn clear_journal(&self) -> Result<(), AreaError> {
        fs::remove_file(self.journal()).map_err(|error| failed(&error))
    }

    // Must run before the database is opened: it leaves one complete set in place.
    pub fn recover(&self) -> Result<Recovery, AreaError> {
        let recovery = match fs::read_to_string(self.journal()) {
            Ok(text) => {
                let exchange = Exchange::decode(&text).ok_or(AreaError::Unexpected)?;
                let recovery = self.settle(exchange)?;
                self.clear_journal()?;
                recovery
            }
            Err(error) if error.kind() == ErrorKind::NotFound => Recovery::Nothing,
            Err(error) => return Err(failed(&error)),
        };
        for leftover in [self.root.join(RESTORE), self.scratch()] {
            let _ = fs::remove_dir_all(leftover);
        }
        Ok(recovery)
    }

    fn settle(&self, exchange: Exchange) -> Result<Recovery, AreaError> {
        let (data, incoming) = (self.data(), self.incoming(exchange));
        let kept = exchange.outgoing.map(|id| self.kept(id));
        let moved = kept.as_ref().is_some_and(|kept| kept.is_dir());
        match (incoming.is_dir(), data.is_dir(), kept) {
            (_, true, Some(_)) if !moved => Ok(Recovery::Undone),
            (true, false, kept) if kept.is_none() || moved => {
                rename(&incoming, &data)?;
                Ok(Recovery::Finished)
            }
            (false, true, kept) if kept.is_none() || moved => Ok(Recovery::Finished),
            (false, false, Some(kept)) if moved => {
                rename(&kept, &data)?;
                Ok(Recovery::Undone)
            }
            _ => Err(AreaError::Unexpected),
        }
    }
}

impl RestoreArea for DataRoot {
    fn begin(&self, id: BackupId) -> Result<Box<dyn Staging>, AreaError> {
        let data = self.staged(id).join(DATA);
        fs::create_dir_all(data.join(BLOBS)).map_err(|error| failed(&error))?;
        Ok(Box::new(Staged {
            root: self.clone(),
            id,
            database: data.join(DATABASE),
            abandoned: false,
        }))
    }
}

struct Staged {
    root: DataRoot,
    id: BackupId,
    database: PathBuf,
    abandoned: bool,
}

impl Drop for Staged {
    fn drop(&mut self) {
        // With a journal on disk, recovery decides what happens to the staged files.
        if !self.abandoned && !self.root.journal().exists() {
            let _ = fs::remove_dir_all(self.root.staged(self.id));
        }
    }
}

impl Staging for Staged {
    fn write(&self, item: Item, source: &dyn Payload) -> Result<Box<dyn Payload>, AreaError> {
        let path = match item {
            Item::Database => self.database.clone(),
            Item::Blob(hash) => self.database.with_file_name(BLOBS).join(hash.to_string()),
        };
        write(&path, source)?;
        let file = File::open(&path).map_err(|error| failed(&error))?;
        let size = file.metadata().map_err(|error| failed(&error))?.len();
        Ok(Box::new(Stored {
            file: Mutex::new(file),
            size,
        }))
    }

    fn database(&self) -> &Path {
        &self.database
    }

    fn commit(mut self: Box<Self>) -> Result<Option<BackupId>, AreaError> {
        let outgoing = self.root.data().is_dir().then_some(self.id);
        let result = self.root.exchange(Exchange {
            source: Source::Restore,
            incoming: self.id,
            outgoing,
        });
        self.abandoned = result == Err(AreaError::Interrupted);
        result
    }
}

struct Stored {
    file: Mutex<File>,
    size: u64,
}

impl Payload for Stored {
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

fn write(path: &Path, source: &dyn Payload) -> Result<(), AreaError> {
    let mut file = File::create_new(path).map_err(|error| failed(&error))?;
    let mut buffer = vec![0; CHUNK];
    let mut offset = 0;
    while offset < source.size() {
        let count = source
            .read_at(offset, &mut buffer)
            .map_err(|error| AreaError::Failed(error.0))?;
        if count == 0 {
            return Err(AreaError::Failed("conteúdo menor que o informado".to_owned()));
        }
        file.write_all(&buffer[..count]).map_err(|error| failed(&error))?;
        offset += count as u64;
    }
    file.sync_all().map_err(|error| failed(&error))
}

// Antivirus and indexers hold new files for an instant; a program using the data holds them for long.
fn rename(from: &Path, to: &Path) -> Result<(), AreaError> {
    let mut attempt = 0;
    loop {
        let Err(error) = fs::rename(from, to) else {
            return Ok(());
        };
        let held = error.kind() == ErrorKind::PermissionDenied || error.raw_os_error() == Some(SHARING_VIOLATION);
        attempt += 1;
        if !held || attempt >= ATTEMPTS {
            return Err(if held { AreaError::InUse } else { failed(&error) });
        }
        thread::sleep(PAUSE);
    }
}

fn failed(error: &io::Error) -> AreaError {
    match error.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => AreaError::Full,
        kind => AreaError::Failed(kind.to_string()),
    }
}
