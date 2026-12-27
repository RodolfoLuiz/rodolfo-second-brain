use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use backup::{
    BackupId, BackupLog, BackupStore, Destination, Failure, LogError, Object, ObjectInfo, Payload, Run, RunState,
    Snapshot, SnapshotError, SnapshotSource, StoreError, StoreLock, digest, read_all,
};
use kernel::Sha256;
use time::OffsetDateTime;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    Put,
    Truncate,
}

type Target = fn(Object) -> bool;

#[derive(Default)]
struct State {
    objects: BTreeMap<Object, Vec<u8>>,
    faults: Vec<(Target, Fault, StoreError)>,
    puts: Vec<Object>,
}

#[derive(Default, Clone)]
pub struct InMemoryBackupStore {
    state: Arc<Mutex<State>>,
    busy: Arc<Mutex<bool>>,
}

struct Held(Arc<Mutex<bool>>);

impl StoreLock for Held {}

impl Drop for Held {
    fn drop(&mut self) {
        *lock(&self.0) = false;
    }
}

impl InMemoryBackupStore {
    pub fn fail_put(&self, target: fn(Object) -> bool, error: StoreError) {
        lock(&self.state).faults.push((target, Fault::Put, error));
    }

    pub fn truncate_put(&self, target: fn(Object) -> bool) {
        lock(&self.state)
            .faults
            .push((target, Fault::Truncate, StoreError::Missing));
    }

    pub fn heal(&self) {
        lock(&self.state).faults.clear();
    }

    pub fn puts(&self) -> Vec<Object> {
        lock(&self.state).puts.clone()
    }

    pub fn objects(&self) -> BTreeMap<Object, Vec<u8>> {
        lock(&self.state).objects.clone()
    }

    pub fn set(&self, object: Object, bytes: Vec<u8>) {
        lock(&self.state).objects.insert(object, bytes);
    }

    pub fn delete(&self, object: Object) {
        lock(&self.state).objects.remove(&object);
    }
}

impl BackupStore for InMemoryBackupStore {
    fn destination(&self) -> Destination {
        Destination::Folder
    }

    fn lock(&self) -> Result<Box<dyn StoreLock>, StoreError> {
        let mut busy = lock(&self.busy);
        if *busy {
            return Err(StoreError::Busy);
        }
        *busy = true;
        Ok(Box::new(Held(self.busy.clone())))
    }

    fn list(&self) -> Result<Vec<Object>, StoreError> {
        Ok(lock(&self.state).objects.keys().copied().collect())
    }

    fn size(&self, object: Object) -> Result<Option<u64>, StoreError> {
        Ok(lock(&self.state).objects.get(&object).map(|bytes| bytes.len() as u64))
    }

    fn info(&self, object: Object) -> Result<Option<ObjectInfo>, StoreError> {
        let Some(bytes) = lock(&self.state).objects.get(&object).cloned() else {
            return Ok(None);
        };
        let sha256 = digest(&bytes).map_err(|error| StoreError::Failed(error.0))?;
        Ok(Some(ObjectInfo {
            size: bytes.len() as u64,
            sha256,
        }))
    }

    fn put(&self, object: Object, payload: &dyn Payload) -> Result<(), StoreError> {
        let mut bytes = read_all(payload).map_err(|error| StoreError::Failed(error.0))?;
        let mut state = lock(&self.state);
        state.puts.push(object);
        let fault = state.faults.iter().find(|(target, ..)| target(object)).cloned();
        match fault {
            Some((_, Fault::Put, error)) => return Err(error),
            Some((_, Fault::Truncate, _)) => bytes.truncate(bytes.len() / 2),
            None => {}
        }
        state.objects.insert(object, bytes);
        Ok(())
    }

    fn read(&self, object: Object, offset: u64, buffer: &mut [u8]) -> Result<usize, StoreError> {
        let state = lock(&self.state);
        let bytes = state.objects.get(&object).ok_or(StoreError::Missing)?;
        bytes
            .read_at(offset, buffer)
            .map_err(|error| StoreError::Failed(error.0))
    }

    fn remove(&self, object: Object) -> Result<(), StoreError> {
        lock(&self.state).objects.remove(&object);
        Ok(())
    }
}

#[derive(Default, Clone)]
pub struct InMemoryBackupLog {
    runs: Arc<Mutex<Vec<Run>>>,
}

impl InMemoryBackupLog {
    fn finish(&self, id: BackupId, state: RunState, at: OffsetDateTime) -> Result<(), LogError> {
        let mut runs = lock(&self.runs);
        let run = runs.iter_mut().find(|run| run.id == id);
        let run = run.ok_or_else(|| LogError("execução desconhecida".to_owned()))?;
        run.state = state;
        run.finished_at = Some(at);
        Ok(())
    }
}

impl BackupLog for InMemoryBackupLog {
    fn begin(&self, id: BackupId, destination: Destination, at: OffsetDateTime) -> Result<(), LogError> {
        let mut runs = lock(&self.runs);
        if runs.iter().any(|run| run.id == id) {
            return Err(LogError("execução repetida".to_owned()));
        }
        let run = Run {
            id,
            destination,
            state: RunState::Running,
            started_at: at,
            finished_at: None,
        };
        runs.push(run);
        Ok(())
    }

    fn complete(&self, id: BackupId, at: OffsetDateTime) -> Result<(), LogError> {
        self.finish(id, RunState::Completed, at)
    }

    fn fail(&self, id: BackupId, failure: Failure, at: OffsetDateTime) -> Result<(), LogError> {
        self.finish(id, RunState::Failed(failure), at)
    }

    fn interrupt_running(&self, destination: Destination, at: OffsetDateTime) -> Result<(), LogError> {
        for run in lock(&self.runs).iter_mut() {
            if run.destination == destination && run.state == RunState::Running {
                run.state = RunState::Failed(Failure::Interrupted);
                run.finished_at = Some(at);
            }
        }
        Ok(())
    }

    fn last_completed(&self, destination: Destination) -> Result<Option<OffsetDateTime>, LogError> {
        let runs = lock(&self.runs);
        let completed = runs
            .iter()
            .filter(|run| run.destination == destination && run.state == RunState::Completed);
        Ok(completed.filter_map(|run| run.finished_at).max())
    }

    fn runs(&self) -> Result<Vec<Run>, LogError> {
        let mut runs: Vec<Run> = lock(&self.runs).clone();
        runs.sort_by_key(|run| (run.started_at, run.id));
        Ok(runs)
    }
}

#[derive(Default)]
pub struct FakeSnapshotSource {
    content: Mutex<(Vec<u8>, Vec<Sha256>)>,
}

struct FakeSnapshot(Vec<u8>, Vec<Sha256>);

impl Payload for FakeSnapshot {
    fn size(&self) -> u64 {
        self.0.size()
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, backup::ReadFailed> {
        self.0.read_at(offset, buffer)
    }
}

impl Snapshot for FakeSnapshot {
    fn schema_version(&self) -> u32 {
        4
    }

    fn blobs(&self) -> &[Sha256] {
        &self.1
    }
}

impl FakeSnapshotSource {
    pub fn set(&self, database: &[u8], blobs: &[Sha256]) {
        *lock(&self.content) = (database.to_vec(), blobs.to_vec());
    }
}

impl SnapshotSource for FakeSnapshotSource {
    fn snapshot(&self) -> Result<Box<dyn Snapshot>, SnapshotError> {
        let (database, blobs) = lock(&self.content).clone();
        Ok(Box::new(FakeSnapshot(database, blobs)))
    }
}
