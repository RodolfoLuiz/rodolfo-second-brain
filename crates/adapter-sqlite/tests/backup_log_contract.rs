#![cfg(test)]

use adapter_sqlite::{Database, SqliteBackupLog};
use tempfile::TempDir;
use testkit::backup_log_contract;

fn store() -> (impl Fn() -> SqliteBackupLog, TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("brain.db");
    (move || Database::open(&path).expect("open").backup_log(), dir)
}

backup_log_contract!(store());
