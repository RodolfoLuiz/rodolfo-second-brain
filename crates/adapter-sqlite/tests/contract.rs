#![cfg(test)]

use adapter_sqlite::{Database, SqliteSpaces};
use tempfile::TempDir;
use testkit::space_repository_contract;

fn store() -> (impl Fn() -> SqliteSpaces, TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("brain.db");
    (move || Database::open(&path).expect("open").spaces(), dir)
}

space_repository_contract!(store());
