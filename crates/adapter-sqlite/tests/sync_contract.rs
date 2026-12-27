#![cfg(test)]

use adapter_sqlite::{Database, SqliteDrafts, SqliteSpaces, SqliteSync};
use tempfile::TempDir;
use testkit::sync_repository_contract;

fn store() -> (impl Fn() -> (SqliteSpaces, SqliteSync, SqliteDrafts), TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("brain.db");
    let open = move || {
        let database = Database::open(&path).expect("open");
        (database.spaces(), database.sync_queue(), database.drafts())
    };
    (open, dir)
}

sync_repository_contract!(store());
