#![cfg(test)]

use adapter_sqlite::{Database, SqliteBrain, SqliteSpaces};
use tempfile::TempDir;
use testkit::contract::brain::BrainWorld;
use testkit::{SequentialIds, brain_contract};

fn world() -> (BrainWorld<SqliteBrain, SqliteSpaces>, TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let database = Database::open(&dir.path().join("brain.db")).expect("open");
    let world = BrainWorld {
        brain: database.brain(),
        spaces: database.spaces(),
        ids: SequentialIds::default(),
    };
    (world, dir)
}

brain_contract!(world());
