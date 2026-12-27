#![cfg(test)]

use testkit::{InMemoryBackupLog, InMemoryBackupStore, backup_log_contract, backup_store_contract};

mod store {
    use super::*;

    fn memory() -> (impl Fn() -> InMemoryBackupStore, ()) {
        let store = InMemoryBackupStore::default();
        (move || store.clone(), ())
    }

    backup_store_contract!(memory());
}

mod log {
    use super::*;

    fn memory() -> (impl Fn() -> InMemoryBackupLog, ()) {
        let log = InMemoryBackupLog::default();
        (move || log.clone(), ())
    }

    backup_log_contract!(memory());
}
