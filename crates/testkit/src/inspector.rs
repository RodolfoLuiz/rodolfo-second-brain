use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use reading::{EpubError, EpubInfo, EpubInspector};

#[derive(Debug, Default)]
pub struct FakeInspector {
    known: Mutex<BTreeMap<Vec<u8>, Result<EpubInfo, EpubError>>>,
}

impl FakeInspector {
    pub fn knows(&self, bytes: &[u8], outcome: Result<EpubInfo, EpubError>) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.insert(bytes.to_vec(), outcome);
    }
}

impl EpubInspector for FakeInspector {
    fn inspect(&self, bytes: &[u8]) -> Result<EpubInfo, EpubError> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.get(bytes).cloned().unwrap_or(Err(EpubError::NotEpub))
    }
}
