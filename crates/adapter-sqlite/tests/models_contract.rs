#![cfg(test)]

use adapter_sqlite::{Database, SqliteModels, SqliteSpaces};
use tempfile::TempDir;
use testkit::model_repository_contract;

fn store() -> (impl Fn() -> (SqliteSpaces, SqliteModels), TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("brain.db");
    let open = move || {
        let database = Database::open(&path).expect("open");
        (database.spaces(), database.models())
    };
    (open, dir)
}

model_repository_contract!(store());
