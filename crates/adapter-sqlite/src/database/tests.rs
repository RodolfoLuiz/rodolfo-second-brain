use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread;

use kernel::{NoteId, SpaceId, UuidV7};
use notes::{Author, Note, NoteChange, NoteRepository, StoredLink, Tag, Text, Title};
use rusqlite::Connection;
use rusqlite_migration::M;
use spaces::{Space, SpaceKind, SpaceName, SpaceRepository};
use tempfile::TempDir;
use time::macros::datetime;

use super::{Database, MIGRATIONS, OpenError, lock};

const FIRST: M<'static> = M::up(
    "CREATE TABLE parent (id INTEGER PRIMARY KEY, label TEXT NOT NULL);
     CREATE TABLE child (parent_id INTEGER NOT NULL REFERENCES parent (id) ON DELETE CASCADE);",
);
const SECOND: M<'static> = M::up("ALTER TABLE parent ADD COLUMN extra TEXT;");
const BROKEN: M<'static> = M::up(
    "ALTER TABLE parent ADD COLUMN extra TEXT;
     DELETE FROM parent;
     INSERT INTO nowhere VALUES (1);",
);
const SHARED_PATH: &str = "BRAIN_TEST_SHARED_DATABASE";
const SHARED_MIGRATIONS: [M<'static>; 2] = [
    M::up(
        "CREATE TABLE applied (n INTEGER NOT NULL);
         WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < 100000)
         INSERT INTO applied SELECT n FROM s;",
    ),
    M::up("CREATE TABLE once (n INTEGER NOT NULL); INSERT INTO once VALUES (1);"),
];

fn scratch() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("data").join("brain.db");
    (dir, path)
}

fn open(path: &Path, migrations: &[M<'_>]) -> Database {
    Database::migrating(path, migrations).expect("open")
}

fn seed(path: &Path) {
    let database = open(path, &[FIRST]);
    database
        .connection()
        .execute_batch("INSERT INTO parent VALUES (1, 'sintetico'); INSERT INTO child VALUES (1);")
        .expect("seed");
}

fn count(connection: &Connection, table: &str) -> i64 {
    let sql = format!("SELECT count(*) FROM {table}");
    connection.query_row(&sql, [], |row| row.get(0)).expect("count")
}

fn version(connection: &Connection) -> i64 {
    connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("version")
}

fn pragmas(database: &Database) -> (String, i64, i64) {
    let connection = database.connection();
    let journal = connection.query_row("PRAGMA journal_mode", [], |row| row.get(0));
    let foreign_keys = connection.query_row("PRAGMA foreign_keys", [], |row| row.get(0));
    let busy = connection.query_row("PRAGMA busy_timeout", [], |row| row.get(0));
    (
        journal.expect("journal"),
        foreign_keys.expect("foreign keys"),
        busy.expect("busy"),
    )
}

fn backups(path: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(path.with_file_name("backups")) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries.map(|entry| entry.expect("entry").path()).collect();
    found.sort();
    found
}

#[test]
fn toda_conexao_usa_wal_chaves_estrangeiras_e_espera_de_cinco_segundos() {
    let (_dir, path) = scratch();
    let expected = ("wal".to_owned(), 1, 5000);

    let created = open(&path, &[FIRST]);
    let reopened = open(&path, &[FIRST]);
    let upgraded = open(&path, &[FIRST, SECOND]);
    let strict = Database::current(&path, &[FIRST, SECOND]).expect("current");

    for database in [created, reopened, upgraded, strict] {
        assert_eq!(pragmas(&database), expected);
    }
}

#[test]
fn copia_so_quando_ha_dados_a_converter() {
    let (_dir, path) = scratch();
    seed(&path);
    open(&path, &[FIRST]);
    assert_eq!(backups(&path), Vec::<PathBuf>::new());

    let upgraded = open(&path, &[FIRST, SECOND]);

    assert_eq!(version(&upgraded.connection()), 2);
    let copies = backups(&path);
    assert_eq!(copies.len(), 1);
    let copy = Connection::open(&copies[0]).expect("backup");
    assert_eq!(
        (version(&copy), count(&copy, "parent"), count(&copy, "child")),
        (1, 1, 1)
    );
    assert!(copy.prepare("SELECT extra FROM parent").is_err());
}

#[test]
fn conversao_com_falha_preserva_os_dados() {
    let (_dir, path) = scratch();
    seed(&path);

    let first = Database::migrating(&path, &[FIRST, BROKEN]).expect_err("broken migration");
    let second = Database::migrating(&path, &[FIRST, BROKEN]).expect_err("broken migration");

    let copies = backups(&path);
    assert_eq!(copies.len(), 2);
    for (error, copy) in [first, second].into_iter().zip(&copies) {
        assert!(error.to_string().contains(&copy.display().to_string()), "{error}");
        assert!(matches!(error, OpenError::Migration { backup: Some(ref path), .. } if path == copy));
        let copy = Connection::open(copy).expect("backup");
        assert_eq!((version(&copy), count(&copy, "parent")), (1, 1));
    }
    let data = Connection::open(&path).expect("data");
    assert_eq!(
        (version(&data), count(&data, "parent"), count(&data, "child")),
        (1, 1, 1)
    );
    assert!(data.prepare("SELECT extra FROM parent").is_err());
}

#[test]
fn falha_ao_criar_um_banco_novo_nao_deixa_tabelas_nem_copia() {
    let (_dir, path) = scratch();

    let error = Database::migrating(&path, &[FIRST, BROKEN]).expect_err("broken migration");

    assert!(matches!(error, OpenError::Migration { backup: None, .. }));
    assert_eq!(backups(&path), Vec::<PathBuf>::new());
    let data = Connection::open(&path).expect("data");
    assert_eq!(version(&data), 0);
    assert_eq!(count(&data, "sqlite_schema"), 0);
}

#[test]
fn sem_copia_os_dados_nao_sao_convertidos() {
    let (_dir, path) = scratch();
    seed(&path);
    fs::write(path.with_file_name("backups"), "no lugar da pasta").expect("block backups");

    let error = Database::migrating(&path, &[FIRST, SECOND]).expect_err("backup must fail");

    assert!(matches!(error, OpenError::Backup(_)), "{error}");
    let data = Connection::open(&path).expect("data");
    assert_eq!(version(&data), 1);
}

#[test]
fn reconstruir_tabela_na_migracao_nao_apaga_filhos() {
    let (_dir, path) = scratch();
    seed(&path);
    let rebuild = M::up(
        "CREATE TABLE rebuilt (id INTEGER PRIMARY KEY, label TEXT NOT NULL);
         INSERT INTO rebuilt SELECT id, label FROM parent;
         DROP TABLE parent;
         ALTER TABLE rebuilt RENAME TO parent;",
    )
    .foreign_key_check();

    let upgraded = open(&path, &[FIRST, rebuild]);

    assert_eq!(count(&upgraded.connection(), "child"), 1);
    assert_eq!(pragmas(&upgraded).1, 1);
}

#[test]
fn migracao_que_deixa_chave_orfa_e_desfeita() {
    let (_dir, path) = scratch();
    seed(&path);
    let orphan = M::up("DELETE FROM parent;").foreign_key_check();

    let error = Database::migrating(&path, &[FIRST, orphan]).expect_err("orphan");

    assert!(matches!(error, OpenError::Migration { .. }), "{error}");
    let data = Connection::open(&path).expect("data");
    assert_eq!((version(&data), count(&data, "parent")), (1, 1));
}

fn newer(path: &Path, journal: &str) -> Connection {
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    let writer = Connection::open(path).expect("writer");
    let sql = format!(
        "PRAGMA journal_mode = {journal}; PRAGMA wal_autocheckpoint = 0;
         CREATE TABLE future (n INTEGER); INSERT INTO future VALUES (1); PRAGMA user_version = 99;"
    );
    writer.execute_batch(&sql).expect("future data");
    writer
}

fn assert_refused_untouched(path: &Path) {
    let before = fs::read(path).expect("bytes");
    for open in [Database::migrating, Database::current] {
        let error = open(path, &[FIRST]).expect_err("newer database");
        assert!(
            matches!(
                error,
                OpenError::NewerVersion {
                    found: 99,
                    supported: 1
                }
            ),
            "{error}"
        );
        assert_eq!(fs::read(path).expect("bytes"), before);
    }
    assert_eq!(backups(path), Vec::<PathBuf>::new());
}

#[test]
fn dados_de_versao_mais_nova() {
    let (_dir, rollback) = scratch();
    drop(newer(&rollback, "delete"));
    assert_refused_untouched(&rollback);
    let connection = Connection::open(&rollback).expect("data");
    let journal: String = connection
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .expect("journal");
    assert_eq!(journal, "delete");

    let (_dir, live) = scratch();
    let writer = newer(&live, "wal");
    assert_refused_untouched(&live);

    let (_dir, leftover) = scratch();
    fs::create_dir_all(leftover.parent().expect("parent")).expect("dir");
    fs::copy(&live, &leftover).expect("copy main");
    fs::copy(
        live.with_file_name("brain.db-wal"),
        leftover.with_file_name("brain.db-wal"),
    )
    .expect("copy wal");
    assert_refused_untouched(&leftover);
    drop(writer);

    let (_dir, closed) = scratch();
    drop(newer(&closed, "wal"));
    assert_refused_untouched(&closed);
}

#[test]
fn modo_sem_migracao_recusa_banco_antigo_e_inexistente_sem_criar_nada() {
    let (dir, path) = scratch();

    let missing = Database::current(&path, &[FIRST]).expect_err("missing");
    assert!(matches!(missing, OpenError::Missing(_)), "{missing}");
    assert_eq!(fs::read_dir(dir.path()).expect("dir").count(), 0);

    seed(&path);
    let before = fs::read(&path).expect("bytes");
    let older = Database::current(&path, &[FIRST, SECOND]).expect_err("older");
    assert!(
        matches!(older, OpenError::OlderVersion { found: 1, supported: 2 }),
        "{older}"
    );
    assert_eq!(fs::read(&path).expect("bytes"), before);
    assert_eq!(backups(&path), Vec::<PathBuf>::new());
}

#[test]
fn abre_em_outro_processo() {
    let Some(path) = std::env::var_os(SHARED_PATH) else {
        return;
    };
    open(Path::new(&path), &SHARED_MIGRATIONS);
}

#[test]
fn processos_simultaneos_migram_uma_unica_vez() {
    let (_dir, path) = scratch();
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    let gate = lock(&path).expect("gate");
    let children: Vec<Child> = (0..6)
        .map(|_| {
            Command::new(std::env::current_exe().expect("test binary"))
                .args(["--exact", "database::tests::abre_em_outro_processo"])
                .env(SHARED_PATH, &path)
                .stdout(std::process::Stdio::null())
                .spawn()
                .expect("spawn")
        })
        .collect();
    thread::sleep(std::time::Duration::from_millis(500));
    drop(gate);

    for mut child in children {
        assert!(child.wait().expect("child").success());
    }

    let data = Connection::open(&path).expect("data");
    assert_eq!(
        (version(&data), count(&data, "applied"), count(&data, "once")),
        (2, 100_000, 1)
    );
    let check: String = data
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .expect("integrity");
    assert_eq!(check, "ok");
}

#[test]
fn a_migracao_002_preserva_as_notas_e_cria_a_copia() {
    let (_dir, path) = scratch();
    let space = Space {
        id: SpaceId::from(UuidV7::from_parts(1, [1; 10])),
        kind: SpaceKind::Study,
        name: SpaceName::new("ML").expect("name"),
        archived: false,
    };
    let note = Note {
        id: NoteId::from(UuidV7::from_parts(2, [2; 10])),
        space: space.id,
        title: Title::new("Álgebra").expect("title"),
        body: Text::new("corpo sintético\r\n$x$ [[Outra]]"),
        tags: vec![Tag::new("prova").expect("tag")],
        author: Author::User,
        edited_by_user: false,
        created_at: datetime!(2026-03-10 12:00 UTC),
        updated_at: datetime!(2026-03-10 12:00 UTC),
        deleted_at: None,
        revision: 3,
    };
    let links = [StoredLink {
        title: Title::new("Outra").expect("title"),
        target: None,
    }];
    let old = open(&path, &MIGRATIONS[..1]);
    old.spaces().insert(&space).expect("space");
    let change = NoteChange {
        note: &note,
        links: &links,
        bindings: &[],
        attachments: &[],
    };
    old.notes().insert(change).expect("note");
    drop(old);

    let upgraded = open(&path, &MIGRATIONS[..2]);

    assert_eq!(version(&upgraded.connection()), 2);
    assert_eq!(upgraded.spaces().find(space.id).expect("find"), Some(space));
    assert_eq!(upgraded.notes().find(note.id).expect("find"), Some(note.clone()));
    assert_eq!(upgraded.notes().links(note.id).expect("links"), links);
    assert_eq!(count(&upgraded.connection(), "book"), 0);
    let copies = backups(&path);
    assert_eq!(copies.len(), 1);
    let copy = Connection::open(&copies[0]).expect("backup");
    assert_eq!(
        (version(&copy), count(&copy, "note"), count(&copy, "note_tag")),
        (1, 1, 1)
    );
    assert!(copy.prepare("SELECT 1 FROM book").is_err());
}

#[test]
fn a_migracao_003_preserva_os_dados_e_cria_a_copia() {
    let (_dir, path) = scratch();
    let space = "0190b8a4-7c2e-7f31-9a4b-000000000001";
    let hash = "c".repeat(64);
    let old = open(&path, &MIGRATIONS[..2]);
    old.connection()
        .execute_batch(&format!(
            "INSERT INTO space VALUES ('{space}', 'study', 'ML', 'ml', 0);
             INSERT INTO note VALUES ('{space}', '{space}', 't', 't', 'corpo', 'user', 0, 1, 1, NULL, 1);
             INSERT INTO book VALUES ('{hash}', 10, 't', '', NULL, NULL, NULL);
             INSERT INTO study_book VALUES ('{space}', '{hash}', 'a', NULL, 1);
             INSERT INTO annotation VALUES
                 ('{space}', '{space}', '{hash}', 'bookmark', NULL, 'epubcfi(/6/4)', '', '', '', '', 'n', 1, 1, 1);"
        ))
        .expect("seed");
    drop(old);

    let upgraded = open(&path, &MIGRATIONS[..3]);

    assert_eq!(version(&upgraded.connection()), 3);
    for table in ["space", "note", "book", "study_book", "annotation"] {
        assert_eq!(count(&upgraded.connection(), table), 1, "{table}");
    }
    assert_eq!(count(&upgraded.connection(), "card"), 0);
    let copies = backups(&path);
    assert_eq!(copies.len(), 1);
    assert!(copies[0].to_string_lossy().contains(".v2."));
    let copy = Connection::open(&copies[0]).expect("backup");
    assert_eq!((version(&copy), count(&copy, "annotation")), (2, 1));
    assert!(copy.prepare("SELECT 1 FROM card").is_err());
}

#[test]
fn a_migracao_004_preserva_os_dados_e_cria_a_copia() {
    let (_dir, path) = scratch();
    let space = "0190b8a4-7c2e-7f31-9a4b-000000000001";
    let old = open(&path, &MIGRATIONS[..3]);
    old.connection()
        .execute_batch(&format!(
            "INSERT INTO space VALUES ('{space}', 'study', 'ML', 'ml', 0);"
        ))
        .expect("seed");
    drop(old);

    let upgraded = open(&path, &MIGRATIONS[..4]);

    assert_eq!(version(&upgraded.connection()), 4);
    assert_eq!(count(&upgraded.connection(), "space"), 1);
    assert_eq!(count(&upgraded.connection(), "backup_run"), 0);
    let copies = backups(&path);
    assert_eq!(copies.len(), 1);
    let copy = Connection::open(&copies[0]).expect("backup");
    assert_eq!((version(&copy), count(&copy, "space")), (3, 1));
    assert!(copy.prepare("SELECT 1 FROM backup_run").is_err());
}

#[test]
fn a_migracao_005_preserva_os_dados_e_cria_a_copia() {
    let (_dir, path) = scratch();
    let space = "0190b8a4-7c2e-7f31-9a4b-000000000001";
    let note = "0190b8a4-7c2e-7f31-9a4b-000000000011";
    let card = "0190b8a4-7c2e-7f31-9a4b-000000000021";
    let review = "0190b8a4-7c2e-7f31-9a4b-000000000031";
    let hash = "c".repeat(64);
    let tables = [
        "space",
        "note",
        "book",
        "study_book",
        "annotation",
        "card",
        "card_state",
        "review_log",
        "memory_model",
        "study_option",
        "setting",
        "backup_run",
    ];
    let old = open(&path, &MIGRATIONS[..4]);
    old.connection()
        .execute_batch(&format!(
            "INSERT INTO space VALUES ('{space}', 'study', 'ML', 'ml', 0);
             INSERT INTO note VALUES ('{note}', '{space}', 't', 't', 'corpo', 'user', 0, 1, 1, NULL, 1);
             INSERT INTO book VALUES ('{hash}', 10, 't', '', NULL, NULL, NULL);
             INSERT INTO study_book VALUES ('{space}', '{hash}', 'a', NULL, 1);
             INSERT INTO annotation VALUES
                 ('{note}', '{space}', '{hash}', 'bookmark', NULL, 'epubcfi(/6/4)', '', '', '', '', 'n', 1, 1, 1);
             INSERT INTO card VALUES ('{card}', '{space}', 'basic', 'p', 'r', 'note:{note}', 0, 1, 1, NULL, 1);
             INSERT INTO memory_model VALUES ('padrao', 'fsrs-7', '1', 1);
             INSERT INTO card_state VALUES
                 ('{card}', '{space}', 'forward', 1.0, 5.0, 0.5, 'padrao', 10, 600, NULL, 11, NULL);
             INSERT INTO review_log VALUES
                 ('{review}', 1, '{card}', '{space}', 'forward', 1, 'answer', 10, 20000, 'good', 1200,
                  NULL, NULL, 600, NULL, NULL, 'padrao', NULL);
             INSERT INTO study_option VALUES ('{space}', 0.9, 20, 600);
             INSERT INTO setting VALUES ('tema', 'claro');
             INSERT INTO backup_run VALUES ('{note}', 'folder', 'completed', 1, 2, NULL);"
        ))
        .expect("seed");
    drop(old);

    let upgraded = Database::open(&path).expect("upgrade");

    assert_eq!(version(&upgraded.connection()), i64::from(crate::SCHEMA_VERSION));
    for table in tables {
        assert_eq!(count(&upgraded.connection(), table), 1, "{table}");
    }
    for table in ["sync_run", "sync_item", "job", "card_draft"] {
        assert_eq!(count(&upgraded.connection(), table), 0, "{table}");
    }
    let copies = backups(&path);
    assert_eq!(copies.len(), 1);
    assert!(copies[0].to_string_lossy().contains(".v4."));
    let copy = Connection::open(&copies[0]).expect("backup");
    assert_eq!((version(&copy), count(&copy, "review_log")), (4, 1));
    assert!(copy.prepare("SELECT 1 FROM job").is_err());
}

#[test]
fn a_held_database_keeps_a_migration_waiting_until_it_is_dropped() {
    let (_dir, path) = scratch();
    seed(&path);
    let held = Database::held(&path, &[FIRST]).expect("held");
    let another = Database::held(&path, &[FIRST]).expect("a second holder");
    let migrating = {
        let path = path.clone();
        thread::spawn(move || drop(open(&path, &[FIRST, SECOND])))
    };

    thread::sleep(std::time::Duration::from_millis(300));
    assert!(!migrating.is_finished());
    assert_eq!(version(&held.connection()), 1);
    drop((held, another));
    migrating.join().expect("migrated");

    let refused = Database::held(&path, &[FIRST]).expect_err("newer");
    assert!(matches!(refused, OpenError::NewerVersion { found: 2, supported: 1 }));
}

#[test]
fn a_held_database_is_never_created_nor_migrated() {
    let (_dir, path) = scratch();
    assert!(matches!(Database::held(&path, &[FIRST]), Err(OpenError::Missing(_))));
    assert!(!path.exists());
    seed(&path);
    let refused = Database::held(&path, &[FIRST, SECOND]).expect_err("older");
    assert!(matches!(refused, OpenError::OlderVersion { found: 1, supported: 2 }));
    assert!(backups(&path).is_empty());
}

#[test]
fn every_connection_of_the_adapter_has_the_vector_extension() {
    let (_dir, path) = scratch();
    let created = Database::open(&path).expect("open");
    let current = Database::open_current(&path).expect("current");
    let held = Database::open_held(&path).expect("held");

    for database in [created, current, held] {
        let version: String = database
            .connection()
            .query_row("SELECT vec_version()", [], |row| row.get(0))
            .expect("vec_version");
        assert_eq!(version, "v0.1.9");
    }
}

#[test]
fn the_brain_migration_copies_the_data_first_and_an_older_reader_waits_for_it() {
    let (_dir, path) = scratch();
    let old = open(&path, &MIGRATIONS[..5]);
    old.connection()
        .execute_batch("INSERT INTO setting VALUES ('tema', 'claro');")
        .expect("seed");
    drop(old);
    assert!(matches!(
        Database::open_held(&path),
        Err(OpenError::OlderVersion {
            found: 5,
            supported: 11
        })
    ));

    let upgraded = Database::open(&path).expect("upgrade");

    assert_eq!(version(&upgraded.connection()), 11);
    assert_eq!(count(&upgraded.connection(), "chunk"), 0);
    let copies = backups(&path);
    assert_eq!(copies.len(), 1);
    assert!(copies[0].to_string_lossy().contains(".v5."));
    let copy = Connection::open(&copies[0]).expect("backup");
    assert_eq!((version(&copy), count(&copy, "setting")), (5, 1));
}

#[test]
fn a_migracao_010_preserva_os_estudos_e_cria_a_copia() {
    let (_dir, path) = scratch();
    let space = "0190b8a4-7c2e-7f31-9a4b-000000000001";
    let old = open(&path, &MIGRATIONS[..9]);
    old.connection()
        .execute_batch(&format!(
            "INSERT INTO space VALUES ('{space}', 'study', 'ML', 'ml', 0);
             INSERT INTO study_option VALUES ('{space}', 0.9, 20, 600);
             INSERT INTO memory_model VALUES ('padrao', 'fsrs-7', '1', 1);"
        ))
        .expect("seed");
    drop(old);

    let upgraded = Database::open(&path).expect("upgrade");

    for table in ["space", "study_option", "memory_model"] {
        assert_eq!(count(&upgraded.connection(), table), 1, "{table}");
    }
    for table in ["model_option", "model_evaluation", "model_activation"] {
        assert_eq!(count(&upgraded.connection(), table), 0, "{table}");
    }
    let copies = backups(&path);
    assert_eq!(copies.len(), 1);
    assert!(copies[0].to_string_lossy().contains(".v9."));
}

#[test]
fn a_migracao_das_aulas_com_livro_nao_altera_as_linhas_existentes() {
    let (_dir, path) = scratch();
    let hash = "c".repeat(64);
    let space = "0190b8a4-7c2e-7f31-9a4b-000000000001";
    let tables = ["space", "book", "study_book", "annotation", "class_event"];
    let rows = |connection: &Connection| -> Vec<Vec<String>> {
        let dump = |table: &&str| {
            let mut statement = connection.prepare(&format!("SELECT * FROM {table}")).expect("table");
            let columns = statement.column_count();
            let read = statement.query_map([], |row| {
                (0..columns)
                    .map(|column| row.get_ref(column).map(|value| format!("{value:?}")))
                    .collect::<rusqlite::Result<Vec<_>>>()
            });
            let lines = read.expect("rows").map(|row| row.expect("row").join("|"));
            lines.collect::<Vec<_>>()
        };
        tables.iter().map(dump).collect()
    };
    let before = {
        let database = open(&path, &MIGRATIONS[..10]);
        let connection = database.connection();
        connection
            .execute_batch(&format!(
                "INSERT INTO space VALUES ('{space}', 'study', 'ml', 'ml', 0);
                 INSERT INTO book VALUES ('{hash}', 10, 't', '', NULL, NULL, NULL);
                 INSERT INTO study_book VALUES ('{space}', '{hash}', 'a', 'epubcfi(/6/4)', 1);
                 INSERT INTO annotation VALUES ('0190b8a4-7c2e-7f31-9a4b-000000000041', '{space}', '{hash}',
                     'highlight', 'blue', 'epubcfi(/6/4)', 'q', 'b', 'a', 'c', 'nota', 1, 2, 3);
                 INSERT INTO class_event VALUES ('0190b8a4-7c2e-7f31-9a4b-000000000051', 'aulas', 'um', 'ML T1',
                     1, 2, 0, 0, '{space}', NULL, NULL, NULL, NULL);"
            ))
            .expect("seed");
        rows(&connection)
    };

    let database = open(&path, MIGRATIONS);

    let connection = database.connection();
    assert_eq!(version(&connection), 11);
    assert_eq!(rows(&connection), before);
    assert!(before.iter().all(|table| table.len() == 1));
    assert_eq!(
        (count(&connection, "annotation_class"), count(&connection, "class_book")),
        (0, 0)
    );
}
