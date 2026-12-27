#![cfg(test)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use adapter_sqlite::{
    BLOB_COLUMNS, BLOB_REFERENCES, CONTENT_HASHES, Database, SCHEMA_VERSION, SqliteDatabaseCheck, SqliteSnapshots,
};
use backup::{CheckError, DatabaseCheck, Payload, Snapshot, SnapshotError, SnapshotSource, read_all};
use kernel::Sha256;
use rusqlite::Connection;
use tempfile::TempDir;

const SPACE: &str = "0190b8a4-7c2e-7f31-9a4b-000000000001";
const NOTE: &str = "0190b8a4-7c2e-7f31-9a4b-000000000011";

struct World {
    dir: TempDir,
    database: PathBuf,
}

fn world() -> World {
    let dir = tempfile::tempdir().expect("tempdir");
    let database = dir.path().join("brain.db");
    Database::open(&database).expect("open");
    World { dir, database }
}

fn hash(n: u8) -> String {
    format!("{n:02x}").repeat(32)
}

fn connect(path: &Path) -> Connection {
    let connection = Connection::open(path).expect("connection");
    connection.busy_timeout(Duration::from_secs(5)).expect("timeout");
    connection.pragma_update(None, "foreign_keys", true).expect("fk");
    connection
}

fn seed(connection: &Connection) {
    connection
        .execute_batch(&format!(
            "INSERT INTO space VALUES ('{SPACE}', 'study', 'ML', 'ml', 0);
             INSERT INTO note VALUES ('{NOTE}', '{SPACE}', 't', 't', 'versao 0', 'user', 0, 1, 1, NULL, 1);
             INSERT INTO note_tag VALUES ('{NOTE}', '{SPACE}', 'versao 0', 'versao 0');
             INSERT INTO attachment VALUES ('{NOTE}', '{SPACE}', '{NOTE}', '{}', 'image/png', 'a.png', 1);
             INSERT INTO book VALUES ('{}', 10, 't', '', NULL, '{}', 'image/png');
             INSERT INTO book VALUES ('{}', 10, 't', '', NULL, NULL, NULL);
             INSERT INTO backup_run VALUES ('{NOTE}', 'folder', 'completed', 1, 2, NULL);",
            hash(1),
            hash(2),
            hash(3),
            hash(1),
        ))
        .expect("seed");
}

impl World {
    fn snapshots(&self) -> SqliteSnapshots {
        SqliteSnapshots::new(self.database.clone(), self.dir.path().join("scratch"))
    }

    fn take(&self) -> Box<dyn Snapshot> {
        self.snapshots().snapshot().expect("snapshot")
    }

    fn open_copy(&self, snapshot: &dyn Payload) -> Connection {
        let path = self.dir.path().join("copy.db");
        fs::write(&path, read_all(&WholePayload(snapshot)).expect("read")).expect("write");
        Connection::open(path).expect("copy")
    }
}

struct WholePayload<'a>(&'a dyn Payload);

impl Payload for WholePayload<'_> {
    fn size(&self) -> u64 {
        self.0.size()
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, backup::ReadFailed> {
        self.0.read_at(offset, buffer)
    }
}

fn text(connection: &Connection, sql: &str) -> String {
    connection.query_row(sql, [], |row| row.get(0)).expect(sql)
}

fn sound(connection: &Connection) {
    assert_eq!(text(connection, "PRAGMA integrity_check"), "ok");
    let mut statement = connection.prepare("PRAGMA foreign_key_check").expect("fk");
    assert!(!statement.exists([]).expect("fk"));
}

#[test]
fn retrato_e_um_arquivo_integro_com_os_blobs_citados_e_sem_o_registro_de_execucoes() {
    let world = world();
    seed(&connect(&world.database));

    let snapshot = world.take();

    assert_eq!(snapshot.schema_version(), SCHEMA_VERSION);
    let cited: BTreeSet<String> = snapshot.blobs().iter().map(Sha256::to_string).collect();
    assert_eq!(cited, BTreeSet::from([hash(1), hash(2), hash(3)]));
    let copy = world.open_copy(&*snapshot);
    sound(&copy);
    assert_eq!(text(&copy, "PRAGMA journal_mode"), "delete");
    assert_eq!(text(&copy, "SELECT body FROM note"), "versao 0");
    assert_eq!(text(&copy, "SELECT CAST(count(*) AS TEXT) FROM backup_run"), "0");
    let original = connect(&world.database);
    assert_eq!(text(&original, "SELECT CAST(count(*) AS TEXT) FROM backup_run"), "1");
    drop(snapshot);
    assert_eq!(
        fs::read_dir(world.dir.path().join("scratch")).expect("scratch").count(),
        0
    );
}

#[test]
fn toda_coluna_de_hash_entra_na_lista_de_blobs() {
    let world = world();
    let connection = connect(&world.database);
    let columns = |sql: &str| -> BTreeSet<(String, String)> {
        let mut statement = connection.prepare(sql).expect(sql);
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
        rows.expect(sql).map(|row| row.expect("row")).collect()
    };
    let hashed = columns(
        "SELECT t.name, c.name FROM sqlite_schema AS t, pragma_table_info(t.name) AS c
         WHERE t.type = 'table' AND (
             lower(c.name) LIKE '%sha%' OR lower(c.name) LIKE '%hash%' OR lower(c.name) LIKE '%blob%'
             OR lower(c.name) LIKE '%digest%' OR upper(c.type) = 'BLOB'
             OR t.sql LIKE '%length(' || c.name || ') = 64%'
         )",
    );
    let mut statement = connection
        .prepare(
            "SELECT t.name, f.\"from\", f.\"table\", f.\"to\"
             FROM sqlite_schema AS t, pragma_foreign_key_list(t.name) AS f WHERE t.type = 'table'",
        )
        .expect("foreign keys");
    let rows = statement.query_map([], |row| {
        let from: (String, String) = (row.get(0)?, row.get(1)?);
        Ok((from, (row.get(2)?, row.get(3)?)))
    });
    let keys: Vec<((String, String), (String, String))> =
        rows.expect("foreign keys").map(|row| row.expect("row")).collect();
    let root = ("book".to_owned(), "sha256".to_owned());
    let mut referring = BTreeSet::new();
    while let Some((from, _)) = keys
        .iter()
        .find(|(from, to)| !referring.contains(from) && (*to == root || referring.contains(to)))
    {
        referring.insert(from.clone());
    }
    let owned = |list: &[(&str, &str)]| -> BTreeSet<(String, String)> {
        list.iter()
            .map(|(table, column)| ((*table).to_owned(), (*column).to_owned()))
            .collect()
    };

    assert_eq!(owned(&BLOB_REFERENCES), referring);
    let files: BTreeSet<_> = owned(&BLOB_COLUMNS).union(&referring).cloned().collect();
    let texts = owned(&CONTENT_HASHES);
    assert!(files.is_disjoint(&texts), "hash de texto não pode apontar para arquivo");
    let listed: BTreeSet<_> = files.union(&texts).cloned().collect();
    assert_eq!(hashed, listed, "uma coluna de hash ficou fora de BLOB_COLUMNS");
}

#[test]
fn retrato_durante_escritas_concorrentes_nao_reinicia_nem_trava() {
    let world = world();
    let connection = connect(&world.database);
    seed(&connection);
    connection
        .execute_batch(
            "CREATE TABLE filler (body BLOB NOT NULL);
             WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < 24000)
             INSERT INTO filler SELECT randomblob(4000) FROM s;",
        )
        .expect("filler");
    let stop = AtomicBool::new(false);

    let (writes, started, finished, snapshot) = thread::scope(|scope| {
        let writer = scope.spawn(|| {
            let mut writer = connect(&world.database);
            let mut writes = Vec::new();
            let mut version = 0_u32;
            while !stop.load(Ordering::Relaxed) {
                version += 1;
                let before = Instant::now();
                let edit = writer
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .expect("begin");
                let mark = format!("versao {version}");
                edit.execute("UPDATE note SET body = ?1, revision = revision + 1", [&mark])
                    .expect("note");
                edit.execute("UPDATE note_tag SET tag = ?1", [&mark]).expect("tag");
                edit.commit().expect("commit");
                writes.push((before, before.elapsed()));
                thread::sleep(Duration::from_millis(1));
            }
            writes
        });
        thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        let snapshot = world.take();
        let finished = Instant::now();
        thread::sleep(Duration::from_millis(100));
        stop.store(true, Ordering::Relaxed);
        (writer.join().expect("writer"), started, finished, snapshot)
    });

    let during: Vec<Duration> = writes
        .iter()
        .filter(|(at, waited)| *at >= started && *at + *waited <= finished)
        .map(|(_, waited)| *waited)
        .collect();
    let slowest = writes.iter().map(|(_, waited)| *waited).max().expect("writes");
    let outside = writes
        .iter()
        .filter(|(at, _)| *at < started)
        .map(|(_, waited)| *waited)
        .max()
        .expect("before");
    let report = format!(
        "backup {:?}; {} escritas durante, maior espera {:?}; antes {outside:?}; geral {slowest:?}",
        finished - started,
        during.len(),
        during.iter().max(),
    );
    let _ = fs::write(
        Path::new(env!("CARGO_TARGET_TMPDIR")).join("espera-de-escrita.txt"),
        &report,
    );
    assert!(during.len() >= 3, "{report}");
    assert!(slowest < Duration::from_secs(2), "{report}");

    let copy = world.open_copy(&*snapshot);
    sound(&copy);
    let body = text(&copy, "SELECT body FROM note");
    assert_eq!(text(&copy, "SELECT tag FROM note_tag"), body, "nota pela metade");
    assert!(body.starts_with("versao "), "{body}");
}

#[test]
fn retrato_com_referencia_quebrada_e_recusado() {
    let world = world();
    let connection = connect(&world.database);
    seed(&connection);
    connection.pragma_update(None, "foreign_keys", false).expect("fk");
    connection.execute_batch("DELETE FROM space").expect("orphan");

    let error = world.snapshots().snapshot().map(|_| ()).expect_err("orphan");

    assert_eq!(error, SnapshotError::Integrity);
    assert_eq!(
        fs::read_dir(world.dir.path().join("scratch")).expect("scratch").count(),
        0
    );
}

#[test]
fn banco_ausente_nao_e_criado_pelo_retrato() {
    let world = world();
    let absent = world.dir.path().join("nada.db");
    let snapshots = SqliteSnapshots::new(absent.clone(), world.dir.path().join("scratch"));

    assert!(snapshots.snapshot().is_err());
    assert!(!absent.exists());
}

#[test]
fn inspecao_recusa_versao_mais_nova_e_esquema_incompleto_sem_alterar_o_arquivo() {
    let world = world();
    seed(&connect(&world.database));
    let snapshot = world.take();
    let cases = [
        (format!("PRAGMA user_version = {}", SCHEMA_VERSION + 1), true),
        ("DROP TRIGGER review_log_refuses_delete".to_owned(), false),
        ("DROP TABLE setting".to_owned(), false),
    ];
    for (round, (damage, newer)) in cases.into_iter().enumerate() {
        let path = world.dir.path().join(format!("case-{round}.db"));
        fs::write(&path, read_all(&WholePayload(&*snapshot)).expect("read")).expect("write");
        connect(&path).execute_batch(&damage).expect("damage");
        let before = fs::read(&path).expect("bytes");

        let error = SqliteDatabaseCheck.inspect(&path).expect_err("damaged");

        match error {
            CheckError::NewerVersion { found, supported } => {
                assert!(newer);
                assert_eq!((found, supported), (i64::from(SCHEMA_VERSION) + 1, SCHEMA_VERSION));
            }
            other => assert_eq!((newer, other), (false, CheckError::Integrity)),
        }
        assert_eq!(fs::read(&path).expect("bytes"), before);
    }
    let garbage = world.dir.path().join("garbage.db");
    fs::write(&garbage, "nao e um banco".repeat(100)).expect("garbage");
    assert_eq!(
        SqliteDatabaseCheck.inspect(&garbage).map(|_| ()),
        Err(CheckError::Integrity)
    );
}

#[test]
fn inspecao_aceita_versao_antiga_e_o_preparo_converte_com_copia() {
    let world = world();
    let path = world.dir.path().join("antigo").join("brain.db");
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    let old = Connection::open(&path).expect("old");
    for migration in [
        include_str!("../migrations/001_foundation.sql"),
        include_str!("../migrations/002_reading.sql"),
        include_str!("../migrations/003_cards.sql"),
    ] {
        old.execute_batch(migration).expect("migration");
    }
    old.execute_batch(&format!(
        "PRAGMA user_version = 3; INSERT INTO space VALUES ('{SPACE}', 'study', 'ML', 'ml', 0);"
    ))
    .expect("seed");
    drop(old);

    let inspected = SqliteDatabaseCheck.inspect(&path).expect("inspect");
    assert_eq!(inspected.schema_version, 3);
    SqliteDatabaseCheck.prepare(&path).expect("prepare");

    let upgraded = Connection::open(&path).expect("upgraded");
    assert_eq!(text(&upgraded, "SELECT name FROM space"), "ML");
    assert_eq!(text(&upgraded, "SELECT CAST(count(*) AS TEXT) FROM backup_run"), "0");
    assert!(path.with_file_name("backups").join("brain.db.v3.1.bak").is_file());
    drop(upgraded);
    assert!(!path.with_file_name("brain.db-wal").exists());
}

fn seed_tasks(connection: &Connection) {
    let id = |n: u32| format!("0190b8a4-7c2e-7f31-9a4b-{n:012}");
    let mut sql = format!("INSERT INTO sync_run VALUES ('{}', '{SPACE}', 1);", id(100));
    for (n, state, lease, failure) in [
        (1, "running", "99", "NULL"),
        (2, "pending", "NULL", "NULL"),
        (3, "pending", "NULL", "'quota'"),
        (4, "running", "99", "NULL"),
    ] {
        sql.push_str(&format!(
            "INSERT INTO sync_item VALUES ('{item}', '{run}', '{SPACE}', {n}, 'note:{NOTE}', '{hash}');
             INSERT INTO job VALUES
                 ('{job}', '{SPACE}', '{run}', '{item}', 'cards', '{state}', 1, {lease}, {failure}, 1);",
            item = id(200 + n),
            job = id(300 + n),
            run = id(100),
            hash = hash(n as u8),
        ));
    }
    let draft = |n: u32, item: u32| {
        format!(
            "INSERT INTO card_draft VALUES ('{}', '{SPACE}', 'proposed', 'basic', 'p', 'r', 'basic', 'p', 'r',
                 'note:{NOTE}', NULL, '{}', '{}', 1, NULL, 1, 1, 1);",
            id(400 + n),
            id(100),
            id(200 + item),
        )
    };
    sql.push_str(&draft(1, 1));
    sql.push_str(&draft(4, 4));
    sql.push_str(&format!(
        "UPDATE job SET state = 'done', lease_until = NULL WHERE id = '{}';",
        id(304)
    ));
    connection.execute_batch(&sql).expect("tasks");
}

fn tasks(connection: &Connection) -> String {
    text(
        connection,
        "SELECT group_concat(state || ':' || coalesce(failure, '-') || ':' || (lease_until IS NOT NULL), ' ')
         FROM (SELECT * FROM job ORDER BY id)",
    )
}

const DRAFTS: &str = "SELECT CAST(count(*) AS TEXT) FROM card_draft";

#[test]
fn retrato_nao_leva_tarefa_em_execucao_nem_rascunho_parcial() {
    let world = world();
    let connection = connect(&world.database);
    seed(&connection);
    seed_tasks(&connection);
    let before = tasks(&connection);

    let snapshot = world.take();

    let copy = world.open_copy(&*snapshot);
    sound(&copy);
    assert_eq!(
        tasks(&copy),
        "pending:interrupted:0 pending:interrupted:0 pending:quota:0 done:-:0"
    );
    assert_eq!(text(&copy, DRAFTS), "1");
    assert_eq!(
        (tasks(&connection), text(&connection, DRAFTS)),
        (before, "2".to_owned())
    );
}

#[test]
fn restauracao_tambem_solta_o_que_estava_em_execucao() {
    let world = world();
    let connection = connect(&world.database);
    seed(&connection);
    seed_tasks(&connection);
    drop(connection);

    SqliteDatabaseCheck.prepare(&world.database).expect("prepare");

    let prepared = connect(&world.database);
    assert_eq!(
        tasks(&prepared),
        "pending:interrupted:0 pending:interrupted:0 pending:quota:0 done:-:0"
    );
    assert_eq!(text(&prepared, DRAFTS), "1");
}
