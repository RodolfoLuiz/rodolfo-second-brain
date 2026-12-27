#![cfg(test)]

use adapter_sqlite::{Database, SqliteNotes, SqliteSpaces};
use tempfile::TempDir;
use testkit::note_repository_contract;

fn store() -> (impl Fn() -> (SqliteSpaces, SqliteNotes), TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("brain.db");
    let open = move || {
        let database = Database::open(&path).expect("open");
        (database.spaces(), database.notes())
    };
    (open, dir)
}

note_repository_contract!(store());
