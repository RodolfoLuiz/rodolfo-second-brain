use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use notes::{Entry, ExportTarget, TargetError};

#[derive(Debug, Default)]
pub struct InMemoryExport {
    files: Mutex<BTreeMap<String, (String, Vec<u8>)>>,
}

impl InMemoryExport {
    pub fn put(&self, path: &str, bytes: &[u8]) {
        self.lock()
            .insert(path.to_lowercase(), (path.to_owned(), bytes.to_vec()));
    }

    pub fn paths(&self) -> Vec<String> {
        self.lock().values().map(|(path, _)| path.clone()).collect()
    }

    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.lock().get(&path.to_lowercase()).map(|(_, bytes)| bytes.clone())
    }

    pub fn text(&self, path: &str) -> Option<String> {
        self.read(path).and_then(|bytes| String::from_utf8(bytes).ok())
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, (String, Vec<u8>)>> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ExportTarget for InMemoryExport {
    fn probe(&self, path: &str) -> Result<Entry, TargetError> {
        Ok(if self.lock().contains_key(&path.to_lowercase()) {
            Entry::File
        } else {
            Entry::Absent
        })
    }

    fn write(&self, path: &str, bytes: &[u8], replace: bool) -> Result<(), TargetError> {
        if !replace && self.lock().contains_key(&path.to_lowercase()) {
            return Err(TargetError::AlreadyExists);
        }
        self.put(path, bytes);
        Ok(())
    }
}
