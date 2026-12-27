#![cfg(test)]

use std::fs;
use std::path::{Path, PathBuf};

use adapter_sqlite::{CONTENT_HASHES, Database, SCHEMA_VERSION, SqliteDatabaseCheck, SqliteSnapshots};
use backup::{CheckError, DatabaseCheck, SnapshotSource, read_all};
use brain::{ChunkIndex, Model, ModelName};
use kernel::SpaceId;
use rusqlite::Connection;
use tempfile::TempDir;
use testkit::SequentialIds;
use testkit::contract::brain::BrainWorld;

struct Indexed {
    dir: TempDir,
    path: PathBuf,
    ml: SpaceId,
}

fn model() -> Model {
    Model {
        name: ModelName("m".to_owned()),
        dimensions: 2,
    }
}

fn found(database: &Database, ml: SpaceId) -> (usize, usize) {
    let scope = spaces::Spaces::new(&database.spaces(), &SequentialIds::default())
        .search_scope(ml)
        .expect("scope");
    let brain = database.brain();
    let text = brain.search_text(&scope, "atencao", 5).expect("text");
    let vector = brain
        .search_vectors(&scope, &model().name, &[1.0, 0.0], 5)
        .expect("vector");
    (text[0].hits.len(), vector[0].hits.len())
}

fn indexed() -> Indexed {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("brain.db");
    let database = Database::open(&path).expect("open");
    let world = BrainWorld {
        brain: database.brain(),
        spaces: database.spaces(),
        ids: SequentialIds::default(),
    };
    let (ml, french) = (world.study("ML"), world.study("Francês"));
    world.brain.register_model(&model()).expect("model");
    for space in [ml, french] {
        let chunk = world.index(space, "a atenção").expect("index");
        let vectors = [(chunk.id, vec![1.0, 0.0])];
        world
            .brain
            .store_vectors(space, &model().name, &vectors)
            .expect("vector");
    }
    Indexed { dir, path, ml }
}

#[test]
fn a_database_with_an_index_passes_the_restore_check() {
    let indexed = indexed();

    let inspected = SqliteDatabaseCheck.inspect(&indexed.path).expect("inspect");

    assert_eq!(inspected.schema_version, SCHEMA_VERSION);
}

#[test]
fn the_snapshot_carries_the_index_and_can_be_restored_and_searched() {
    let indexed = indexed();
    let scratch = indexed.dir.path().join("scratch");
    let snapshot = SqliteSnapshots::new(indexed.path.clone(), scratch)
        .snapshot()
        .expect("snapshot");
    let restored = indexed.dir.path().join("restored").join("brain.db");
    fs::create_dir_all(restored.parent().expect("parent")).expect("folder");
    fs::write(&restored, read_all(&*snapshot).expect("read")).expect("write");

    SqliteDatabaseCheck.inspect(&restored).expect("inspect");
    SqliteDatabaseCheck.prepare(&restored).expect("prepare");

    let database = Database::open(&restored).expect("open");
    assert_eq!(found(&database, indexed.ml), (1, 1));
}

#[test]
fn a_short_lived_connection_searches_the_index_too() {
    let indexed = indexed();

    let held = Database::open_held(&indexed.path).expect("held");

    assert_eq!(found(&held, indexed.ml), (1, 1));
}

#[test]
fn a_table_the_index_did_not_create_is_still_refused() {
    for sql in [
        "CREATE TABLE chunk_fts_99 (x)",
        "CREATE VIRTUAL TABLE chunk_fts_99 USING fts5(title, body)",
        "CREATE TABLE intrusa (x)",
        "DROP TABLE chunk_fts_1",
    ] {
        let indexed = indexed();
        Connection::open(&indexed.path)
            .expect("raw")
            .execute_batch(sql)
            .expect(sql);

        let refused = SqliteDatabaseCheck.inspect(&indexed.path);

        assert_eq!(
            refused.map(|found| found.schema_version),
            Err(CheckError::Integrity),
            "{sql}"
        );
    }
}

#[test]
fn the_hash_of_an_excerpt_is_listed_as_content_and_not_as_a_blob() {
    assert!(CONTENT_HASHES.contains(&("chunk", "content_sha256")));
    let indexed = indexed();
    let path: &Path = &indexed.path;
    let inspected = SqliteDatabaseCheck.inspect(path).expect("inspect");
    assert!(inspected.blobs.is_empty());
}
