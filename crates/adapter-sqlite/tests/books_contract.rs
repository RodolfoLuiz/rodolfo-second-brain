#![cfg(test)]

use adapter_sqlite::{Database, SqliteBooks, SqliteSpaces};
use tempfile::TempDir;
use testkit::book_repository_contract;

fn store() -> (impl Fn() -> (SqliteSpaces, SqliteBooks), TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("brain.db");
    let open = move || {
        let database = Database::open(&path).expect("open");
        (database.spaces(), database.books())
    };
    (open, dir)
}

book_repository_contract!(store());
