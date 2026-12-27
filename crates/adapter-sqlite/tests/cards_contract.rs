#![cfg(test)]

use adapter_sqlite::{Database, SqliteCards, SqliteSpaces};
use tempfile::TempDir;
use testkit::card_repository_contract;

fn store() -> (impl Fn() -> (SqliteSpaces, SqliteCards), TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("brain.db");
    let open = move || {
        let database = Database::open(&path).expect("open");
        (database.spaces(), database.cards())
    };
    (open, dir)
}

card_repository_contract!(store());
