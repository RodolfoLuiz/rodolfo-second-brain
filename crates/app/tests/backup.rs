#![cfg(test)]

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use adapter_sqlite::{Database, SCHEMA_VERSION, SqliteDatabaseCheck, SqliteSnapshots};
use adapter_system::{
    BACKUP_DIRECTORY, DataRoot, FolderStore, FsBlobStore, Recovery, Step, SystemClock, UuidV7Generator,
};
use app::{SpacesReach, open_data};
use backup::{
    AreaError, BackupId, Backups, CheckError, Completed, ManifestError, Payload, Ports, ReadFailed, RestoreError,
    Restored, Restorer, Snapshot, SnapshotError, SnapshotSource,
};
use brain::{
    Authorship, Chunk, ChunkIndex, GraphRepository, Interval, Language, Model, ModelName, Node, NodeKind, Question,
    QuestionSet, Run,
};
use kernel::{BlobStore, ChunkId, IdGenerator, NodeId, NoteId, Secret, SecretStore, Sha256, SourceRef, SpaceId};
use notes::{NoteDraft, NoteEdit, Notes};
use rusqlite::Connection;
use rusqlite::types::Value;
use spaces::{SpaceKind, Spaces};
use tempfile::TempDir;
use testkit::InMemorySecretStore;
use time::macros::datetime;

const CHILD_ROOT: &str = "BRAIN_TEST_RESTORE_ROOT";
const CHILD_STORE: &str = "BRAIN_TEST_RESTORE_STORE";
const CHILD_BACKUP: &str = "BRAIN_TEST_RESTORE_BACKUP";
const CHILD_STEP: &str = "BRAIN_TEST_RESTORE_STEP";
const CHILD_MARKER: &str = "BRAIN_TEST_RESTORE_MARKER";
const STEPS: [Step; 5] = [
    Step::Staged,
    Step::Journaled,
    Step::OldMoved,
    Step::NewMoved,
    Step::Finished,
];

struct World {
    _dir: TempDir,
    root: PathBuf,
    folder: PathBuf,
}

fn world() -> World {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("app");
    let folder = dir.path().join("escolhida");
    fs::create_dir_all(&folder).expect("folder");
    World {
        root,
        folder,
        _dir: dir,
    }
}

fn ids() -> UuidV7Generator {
    UuidV7Generator::new(Arc::new(SystemClock))
}

fn take_backup_from(source: &dyn SnapshotSource, root: &DataRoot, folder: &Path, database: &Database) -> Completed {
    let ports = Ports {
        source,
        blobs: &FsBlobStore::new(root.blobs()),
        store: &FolderStore::new(folder.to_owned()),
        log: &database.backup_log(),
        clock: &SystemClock,
        ids: &ids(),
    };
    Backups::new(ports, "0.1.0").run(&|| false).expect("backup")
}

fn snapshots(root: &DataRoot) -> SqliteSnapshots {
    SqliteSnapshots::new(root.database(), root.scratch())
}

fn restore(root: &DataRoot, folder: &Path, id: BackupId) -> Result<Restored, RestoreError> {
    let store = FolderStore::new(folder.to_owned());
    let ids = ids();
    let restorer = Restorer {
        store: &store,
        area: root,
        database: &SqliteDatabaseCheck,
        ids: &ids,
    };
    restorer.prepare(id)?.apply()
}

impl World {
    fn data(&self) -> DataRoot {
        DataRoot::new(self.root.clone())
    }

    fn open(&self) -> Database {
        open_data(&self.data()).expect("open")
    }

    fn backup(&self) -> BackupId {
        let database = self.open();
        take_backup_from(&snapshots(&self.data()), &self.data(), &self.folder, &database).id
    }

    fn sql(&self) -> Connection {
        let connection = Connection::open(self.data().database()).expect("connection");
        connection.busy_timeout(Duration::from_secs(5)).expect("timeout");
        connection.pragma_update(None, "foreign_keys", true).expect("fk");
        connection
    }

    fn contents(&self) -> Contents {
        contents(&self.data())
    }

    fn change(&self) {
        let blob = FsBlobStore::new(self.data().blobs())
            .put(b"imagem posterior")
            .expect("blob");
        self.sql()
            .execute_batch(&format!(
                "UPDATE note SET body = 'alterado depois do backup', revision = revision + 1;
                 INSERT INTO setting VALUES ('posterior', 'sim');
                 UPDATE attachment SET sha256 = '{blob}';"
            ))
            .expect("change");
    }

    fn backup_path(&self, id: BackupId) -> PathBuf {
        self.folder.join(BACKUP_DIRECTORY).join("backups").join(id.to_string())
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Contents {
    tables: BTreeMap<String, Vec<Vec<Value>>>,
    blobs: BTreeMap<String, Vec<u8>>,
}

fn tables(connection: &Connection) -> BTreeMap<String, Vec<Vec<Value>>> {
    let mut statement = connection
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\'")
        .expect("schema");
    let names: Vec<String> = statement
        .query_map([], |row| row.get(0))
        .expect("schema")
        .map(|name| name.expect("name"))
        .collect();
    names
        .into_iter()
        .map(|name| {
            let width = connection
                .prepare(&format!("SELECT * FROM {name}"))
                .expect("columns")
                .column_count();
            let order: Vec<String> = (1..=width).map(|column| column.to_string()).collect();
            let sql = format!("SELECT * FROM {name} ORDER BY {}", order.join(", "));
            let mut statement = connection.prepare(&sql).expect("table");
            let rows = statement
                .query_map([], |row| (0..width).map(|column| row.get(column)).collect())
                .expect("rows")
                .map(|row| row.expect("row"))
                .collect();
            (name, rows)
        })
        .collect()
}

fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let name = path
                    .strip_prefix(root)
                    .expect("relative")
                    .to_string_lossy()
                    .into_owned();
                found.insert(name, fs::read(&path).expect("bytes"));
            }
        }
    }
    found
}

fn contents(data: &DataRoot) -> Contents {
    let connection = Connection::open(data.database()).expect("connection");
    let mut tables = tables(&connection);
    tables.remove("backup_run").expect("backup_run");
    Contents {
        tables,
        blobs: files(&data.blobs()),
    }
}

fn seed(world: &World) {
    drop(world.open());
    let blobs = FsBlobStore::new(world.data().blobs());
    let put = |bytes: &[u8]| blobs.put(bytes).expect("blob");
    let (image, book, cover, plain) = (put(b"imagem"), put(b"livro um"), put(b"capa"), put(b"livro dois"));
    let figure = put(b"figura que so o card guarda");
    let sketch = put(b"figura que so o rascunho guarda");
    let id = |n: u32| format!("0190b8a4-7c2e-7f31-9a4b-{n:012}");
    let (ml, stats, project) = (id(1), id(2), id(3));
    let (note, trashed, other, built) = (id(11), id(12), id(13), id(14));
    let (basic, cloze) = (id(21), id(22));
    let sql = format!(
        "INSERT INTO space VALUES ('{ml}', 'study', 'ML', 'ml', 0);
         INSERT INTO space VALUES ('{stats}', 'study', 'Estatística', 'estatística', 0);
         INSERT INTO space VALUES ('{project}', 'project', 'brain', 'brain', 1);
         INSERT INTO space_link VALUES ('{ml}', '{stats}');
         INSERT INTO note VALUES ('{note}', '{ml}', 'Álgebra', 'álgebra', 'corpo $x$ [[Média]]', 'user', 0, 1, 2, NULL, 3);
         INSERT INTO note VALUES ('{trashed}', '{ml}', 'Velha', 'velha', 'na lixeira', 'tool', 1, 1, 2, 5, 2);
         INSERT INTO note VALUES ('{other}', '{stats}', 'Média', 'média', 'ação', 'user', 0, 1, 1, NULL, 1);
         INSERT INTO note_link VALUES ('{note}', '{ml}', 'Média', 'média', '{other}', '{stats}');
         INSERT INTO note_link VALUES ('{note}', '{ml}', 'Sem destino', 'sem destino', NULL, NULL);
         INSERT INTO note_tag VALUES ('{note}', '{ml}', 'prova', 'prova');
         INSERT INTO note_template VALUES ('{note}', '{ml}', 'Aula', 'aula', '# Aula');
         INSERT INTO attachment VALUES ('{note}', '{ml}', '{note}', '{image}', 'image/png', 'a.png', 1);
         INSERT INTO note VALUES ('{built}', '{project}', 'Camadas', 'camadas', 'ports', 'user', 0, 1, 1, NULL, 1);
         INSERT INTO project_note VALUES ('{built}', '{project}', 'done', 2, '{image}', 3);
         INSERT INTO project_repo VALUES ('{built}', '{project}', 'C:\\exemplo\\um', 'https://example.org/um.git');
         INSERT INTO calendar_source VALUES ('aulas@exemplo.invalid', 'marcador', 90);
         INSERT INTO class_rule VALUES ('{ml}', 'Álgebra');
         INSERT INTO class_event VALUES ('{note}', 'aulas@exemplo.invalid', 'um', 'Álgebra T1', 1, 2, 0, 0, '{ml}',
             '{note}', '{ml}', NULL, NULL);
         INSERT INTO class_event VALUES ('{other}', 'aulas@exemplo.invalid', 'dois', 'Álgebra T2', 3, 4, 1, 1, NULL,
             NULL, NULL, '{cloze}', '{ml}');
         INSERT INTO setting VALUES ('tema', 'claro');
         INSERT INTO book VALUES ('{book}', 8, 'Um', 'Autora', 'pt', '{cover}', 'image/png');
         INSERT INTO book VALUES ('{plain}', 10, NULL, '', NULL, NULL, NULL);
         INSERT INTO study_book VALUES ('{ml}', '{book}', 'um', 'epubcfi(/6/4)', 1);
         INSERT INTO study_book VALUES ('{stats}', '{plain}', 'dois', NULL, 1);
         INSERT INTO annotation VALUES
             ('{note}', '{ml}', '{book}', 'highlight', 'green', 'epubcfi(/6/6)', 'trecho', 'a', 'b', 'c', 'nota', 1, 2, 2);
         INSERT INTO annotation VALUES
             ('{other}', '{ml}', '{book}', 'bookmark', NULL, 'epubcfi(/6/8)', '', '', '', '', NULL, 1, 1, 1);
         INSERT INTO annotation_class VALUES ('{note}', '{ml}', '{note}');
         INSERT INTO class_book VALUES ('{note}', '{ml}', '{book}');
         INSERT INTO attachment VALUES ('{basic}', '{ml}', '{note}', '{figure}', 'image/png', 'f.png', 1);
         INSERT INTO card VALUES ('{basic}', '{ml}', 'basic', 'pergunta ![f](attachment:{figure})', 'resposta',
             'note:{note}', 0, 1, 1, NULL, 1);
         DELETE FROM attachment WHERE id = '{basic}';
         INSERT INTO card VALUES ('{cloze}', '{ml}', 'cloze', '{{{{c1::x}}}}', NULL, NULL, 1, 1, 1, 9, 2);
         INSERT INTO memory_model VALUES ('padrao', 'fsrs-7', '1,2,3', 1);
         INSERT INTO study_option VALUES ('{ml}', 0.9, 20, 600);
         INSERT INTO card_state VALUES ('{basic}', '{ml}', 'forward', 1.5, 5.0, 0.5, 'padrao', 10, 600, NULL, 11, NULL);
         INSERT INTO review_log VALUES
             ('{note}', 1, '{basic}', '{ml}', 'forward', 1, 'answer', 10, 20000, 'good', 1200,
              NULL, NULL, 600, NULL, NULL, 'padrao', NULL);
         INSERT INTO review_log VALUES
             ('{other}', 2, '{basic}', '{ml}', 'forward', 2, 'undo', 11, 20000, NULL, NULL,
              NULL, NULL, NULL, NULL, NULL, NULL, '{note}');
         INSERT INTO model_option VALUES ('{ml}', 0, 7);
         INSERT INTO model_evaluation VALUES
             (1, '{ml}', 1, 1, 400, 900, 100, 'padrao', 0.4, 0.3, -0.1, -0.2, 9e999, 0.5, 0.1, -9e999, 0.2, NULL);
         INSERT INTO model_activation VALUES (1, '{ml}', 1, 'pinned', 'padrao', 'default', 'padrao', 'default');
         INSERT INTO sync_run VALUES ('{note}', '{ml}', 1);
         INSERT INTO sync_item VALUES ('{note}', '{note}', '{ml}', 0, 'note:{note}', '{image}');
         INSERT INTO sync_item VALUES ('{other}', '{note}', '{ml}', 1, 'note:{other}', '{image}');
         INSERT INTO job VALUES ('{note}', '{ml}', '{note}', '{note}', 'cards', 'running', 1, 9, NULL, 1);
         INSERT INTO job VALUES ('{other}', '{ml}', '{note}', '{other}', 'cards', 'pending', 1, NULL, 'quota', 1);
         INSERT INTO card_draft VALUES
             ('{note}', '{ml}', 'proposed', 'basic', 'p', 'r', 'cloze', '{{{{c1::y}}}}', NULL, 'note:{note}',
              '{image}', '{note}', '{note}', 1, NULL, 1, 2, 1);
         UPDATE job SET state = 'done', lease_until = NULL WHERE id = '{note}';
         INSERT INTO attachment VALUES ('{cloze}', '{ml}', '{note}', '{sketch}', 'image/png', 's.png', 1);
         INSERT INTO card_draft (id, space_id, state, kind, front, back, proposed_kind, proposed_front,
             proposed_back, source, created_at, updated_at, revision)
         VALUES ('{other}', '{ml}', 'proposed', 'basic', '![s](attachment:{sketch})', 'r', 'basic', 'p', 'r',
             'note:{note}', 1, 1, 1);
         DELETE FROM attachment WHERE id = '{cloze}';"
    );
    world.sql().execute_batch(&sql).expect("seed");
    seed_brain(world, &ml, &note, &image.to_string());
}

// Through the brain itself, which creates the index tables of each space and model.
fn seed_brain(world: &World, space: &str, note: &str, hash: &str) {
    let database = world.open();
    let brain = database.brain();
    let space: SpaceId = space.parse().expect("space");
    let source = SourceRef::note(note.parse().expect("note"));
    let chunk = Chunk {
        id: ChunkId::from(ids().next_id()),
        space,
        source: source.clone(),
        hash: hash.parse().expect("hash"),
        title: "Álgebra".to_owned(),
        headings: vec!["Matrizes".to_owned()],
        body: "atenção ao posto".to_owned(),
    };
    brain
        .replace(space, &source, std::slice::from_ref(&chunk))
        .expect("chunk");
    let model = Model {
        name: ModelName("m".to_owned()),
        dimensions: 2,
    };
    brain.register_model(&model).expect("model");
    brain
        .store_vectors(space, &model.name, &[(chunk.clone(), vec![1.0, 0.0])])
        .expect("vector");
    brain.activate_model(&model.name).expect("active");
    let nodes = [(NodeKind::Note, "nota"), (NodeKind::Concept, "posto")].map(|(kind, key)| {
        let node = Node {
            id: NodeId::from(ids().next_id()),
            space,
            kind,
            key: key.to_owned(),
            label: key.to_owned(),
        };
        brain.put_node(&node).expect("node")
    });
    brain.relate(space, nodes[0], nodes[1], Authorship::Llm).expect("edge");
    world
        .sql()
        .execute_batch(&format!(
            "INSERT INTO eval_question VALUES ('{note}', '{space}', 'pt', 'o que é posto?', '[\"note:{note}\"]', 1);
             INSERT INTO eval_run VALUES ('{note}', 1, '{{}}', '{{}}');"
        ))
        .expect("evaluation");
}

fn seeded() -> World {
    let world = world();
    seed(&world);
    world
}

fn set_of(world: &World) -> (Contents, Contents, BackupId) {
    let id = world.backup();
    let backed_up = world.contents();
    world.change();
    let current = world.contents();
    assert_ne!(backed_up, current);
    (backed_up, current, id)
}

fn leftovers(world: &World) -> bool {
    let restore = world.root.join("restore");
    world.root.join("restore.journal").exists() || fs::read_dir(restore).is_ok_and(|mut found| found.next().is_some())
}

#[test]
fn restaurar() {
    let world = seeded();
    let (backed_up, current, id) = set_of(&world);

    let restored = restore(&world.data(), &world.folder, id).expect("restore");

    drop(world.open());
    assert_eq!(world.contents(), backed_up);
    let previous = restored.previous.expect("previous");
    assert_eq!(world.data().previous().expect("previous"), [previous]);
    assert!(!leftovers(&world));

    let undo = BackupId::from(ids().next_id());
    let replaced = world.data().revert(previous, undo).expect("revert");

    drop(world.open());
    assert_eq!(world.contents(), current);
    assert_eq!(replaced, Some(undo));
    assert_eq!(world.data().previous().expect("previous"), [undo]);
}

#[test]
fn ida_e_volta_com_todos_os_tipos_de_conteudo() {
    let origin = seeded();
    let id = origin.backup();
    let expected = origin.contents();
    for (table, rows) in &expected.tables {
        assert!(
            !rows.is_empty(),
            "a tabela {table} ficou fora da ida e volta; inclua-a em seed"
        );
    }
    assert_eq!(expected.blobs.len(), 6);
    let new_computer = world();

    let restored = restore(&new_computer.data(), &origin.folder, id).expect("restore");

    assert_eq!(restored.previous, None);
    assert_eq!(new_computer.contents(), expected);
    let database = new_computer.open();
    assert_eq!(database.backup_log().runs_len(), 0);
}

trait Runs {
    fn runs_len(&self) -> usize;
}

impl Runs for adapter_sqlite::SqliteBackupLog {
    fn runs_len(&self) -> usize {
        backup::BackupLog::runs(self).expect("runs").len()
    }
}

#[test]
fn restaurar_esquece_as_execucoes_e_nao_as_inventa() {
    let world = seeded();
    let id = world.backup();
    world.backup();
    assert_eq!(world.open().backup_log().runs_len(), 2);

    restore(&world.data(), &world.folder, id).expect("restore");

    assert_eq!(world.open().backup_log().runs_len(), 0);
}

fn flip(path: &Path) {
    let mut bytes = fs::read(path).expect("bytes");
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    fs::write(path, bytes).expect("write");
}

fn blob_in(folder: &Path, content: &[u8]) -> PathBuf {
    let blobs = folder.join(BACKUP_DIRECTORY).join("blobs");
    let found = fs::read_dir(blobs)
        .expect("blobs")
        .map(|entry| entry.expect("entry").path());
    found
        .into_iter()
        .find(|path| fs::read(path).expect("bytes") == content)
        .expect("blob")
}

#[test]
fn backup_corrompido() {
    type Damage = fn(&World, &Path);
    let cases: [(&str, Damage); 7] = [
        ("banco alterado", |_, backup| flip(&backup.join("database.db"))),
        ("banco cortado", |_, backup| {
            fs::write(backup.join("database.db"), "x").expect("cut")
        }),
        ("manifesto alterado", |_, backup| {
            let path = backup.join("manifest.json");
            let text = fs::read_to_string(&path).expect("manifest");
            fs::write(path, text.replace("\"0.1.0\"", "\"0.1.1\"")).expect("edit");
        }),
        ("livro alterado", |world, _| flip(&blob_in(&world.folder, b"livro um"))),
        ("capa faltando", |world, _| {
            fs::remove_file(blob_in(&world.folder, b"capa")).expect("remove")
        }),
        ("banco faltando", |_, backup| {
            fs::remove_file(backup.join("database.db")).expect("remove")
        }),
        ("manifesto faltando", |_, backup| {
            fs::remove_file(backup.join("manifest.json")).expect("remove")
        }),
    ];
    for (name, damage) in cases {
        let world = seeded();
        let (_, current, id) = set_of(&world);
        damage(&world, &world.backup_path(id));
        let before = files(&world.root.join("data"));

        let error = restore(&world.data(), &world.folder, id).expect_err(name);

        assert!(
            matches!(
                error,
                RestoreError::Corrupt(_) | RestoreError::NotComplete | RestoreError::Manifest(ManifestError::Checksum)
            ),
            "{name}: {error}"
        );
        assert_eq!(files(&world.root.join("data")), before, "{name}");
        assert_eq!(world.data().previous().expect("previous"), [], "{name}");
        assert!(!leftovers(&world), "{name}");
        assert_eq!(world.contents(), current, "{name}");
    }
}

#[test]
fn backup_de_formato_ou_esquema_mais_novo_e_recusado() {
    let world = seeded();
    let (_, current, id) = set_of(&world);
    let path = world.backup_path(id).join("manifest.json");
    let original = fs::read(&path).expect("manifest");
    let mut manifest = backup::Manifest::decode(&original).expect("manifest");
    manifest.schema_version = SCHEMA_VERSION + 1;
    fs::write(&path, manifest.encode()).expect("newer schema");

    let error = restore(&world.data(), &world.folder, id).expect_err("newer schema");

    assert!(
        matches!(error, RestoreError::Check(CheckError::NewerVersion { .. })),
        "{error}"
    );
    let text = String::from_utf8(original).expect("text");
    fs::write(&path, text.replace("\"format_version\": 1", "\"format_version\": 2")).expect("newer format");
    let error = restore(&world.data(), &world.folder, id).expect_err("newer format");
    assert!(
        matches!(error, RestoreError::Manifest(ManifestError::NewerFormat { found: 2 })),
        "{error}"
    );
    assert_eq!(world.contents(), current);
    assert!(!leftovers(&world));
}

struct OldDatabase(Vec<u8>);

impl Payload for OldDatabase {
    fn size(&self) -> u64 {
        self.0.size()
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ReadFailed> {
        self.0.read_at(offset, buffer)
    }
}

impl Snapshot for OldDatabase {
    fn schema_version(&self) -> u32 {
        3
    }

    fn blobs(&self) -> &[Sha256] {
        &[]
    }
}

impl SnapshotSource for OldDatabase {
    fn snapshot(&self) -> Result<Box<dyn Snapshot>, SnapshotError> {
        Ok(Box::new(Self(self.0.clone())))
    }
}

#[test]
fn backup_de_esquema_antigo_e_convertido_depois_de_validado_com_copia() {
    let world = seeded();
    let old = world.root.join("antigo.db");
    let connection = Connection::open(&old).expect("old");
    for migration in [
        include_str!("../../adapter-sqlite/migrations/001_foundation.sql"),
        include_str!("../../adapter-sqlite/migrations/002_reading.sql"),
        include_str!("../../adapter-sqlite/migrations/003_cards.sql"),
    ] {
        connection.execute_batch(migration).expect("migration");
    }
    connection
        .execute_batch("PRAGMA user_version = 3; INSERT INTO setting VALUES ('antigo', 'sim');")
        .expect("seed");
    drop(connection);
    let source = OldDatabase(fs::read(&old).expect("bytes"));
    let id = take_backup_from(&source, &world.data(), &world.folder, &world.open()).id;

    restore(&world.data(), &world.folder, id).expect("restore");

    let value: String = world
        .sql()
        .query_row("SELECT value FROM setting WHERE key = 'antigo'", [], |row| row.get(0))
        .expect("setting");
    assert_eq!(value, "sim");
    let version: u32 = world
        .sql()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("version");
    assert_eq!(version, SCHEMA_VERSION);
    let copy = world.data().data().join("backups").join("brain.db.v3.1.bak");
    assert!(copy.is_file());
}

fn interrupting(world: &World, at: Step) -> DataRoot {
    DataRoot::with_interrupt(world.root.clone(), Arc::new(move |step| step == at))
}

fn leave_write_ahead_log(world: &World) {
    let database = world.data().database();
    let connection = world.sql();
    connection
        .pragma_update(None, "wal_autocheckpoint", 0)
        .expect("autocheckpoint");
    connection
        .execute_batch("INSERT INTO setting VALUES ('so no wal', 'sim')")
        .expect("write");
    let suffixes = ["", "-wal", "-shm"];
    let path = |suffix: &str| PathBuf::from(format!("{}{suffix}", database.display()));
    let saved: Vec<Vec<u8>> = suffixes.iter().map(|one| fs::read(path(one)).expect("read")).collect();
    drop(connection);
    for (suffix, bytes) in suffixes.iter().zip(saved) {
        fs::write(path(suffix), bytes).expect("write back");
    }
    assert!(fs::metadata(path("-wal")).expect("wal").len() > 0);
}

fn crashed() -> (World, Contents, Contents, BackupId) {
    let world = seeded();
    let (backed_up, _, id) = set_of(&world);
    leave_write_ahead_log(&world);
    let copy = tempfile::tempdir().expect("tempdir");
    for (name, bytes) in files(&world.root.join("data")) {
        let target = copy.path().join("data").join(name);
        fs::create_dir_all(target.parent().expect("parent")).expect("dir");
        fs::write(target, bytes).expect("copy");
    }
    let current = contents(&DataRoot::new(copy.path().to_owned()));
    assert!(current.tables["setting"].len() > backed_up.tables["setting"].len() + 1);
    (world, backed_up, current, id)
}

fn assert_recovered(world: &World, step: Step, backed_up: &Contents, current: &Contents) {
    let recovery = world.data().recover().expect("recover");
    let (expected_recovery, expected) = match step {
        Step::Staged => (Recovery::Nothing, current),
        Step::Journaled => (Recovery::Undone, current),
        Step::OldMoved | Step::NewMoved => (Recovery::Finished, backed_up),
        Step::Finished => (Recovery::Nothing, backed_up),
    };
    assert_eq!(recovery, expected_recovery, "{step:?}");
    assert!(!leftovers(world), "{step:?}");
    drop(world.open());
    assert_eq!(&world.contents(), expected, "{step:?}");
    assert_eq!(world.data().recover().expect("again"), Recovery::Nothing);
}

#[test]
fn interrupcao_em_cada_passo_deixa_um_conjunto_completo() {
    for step in STEPS {
        let (world, backed_up, current, id) = crashed();

        let error = restore(&interrupting(&world, step), &world.folder, id).expect_err("interrupted");

        assert_eq!(error, RestoreError::Area(AreaError::Interrupted), "{step:?}");
        assert_recovered(&world, step, &backed_up, &current);
    }
}

#[test]
fn interrupcao_ao_voltar_atras_nunca_apaga_a_copia() {
    for step in STEPS {
        let world = seeded();
        let (backed_up, current, id) = set_of(&world);
        let previous = restore(&world.data(), &world.folder, id)
            .expect("restore")
            .previous
            .expect("previous");

        let undo = BackupId::from(ids().next_id());
        let error = interrupting(&world, step)
            .revert(previous, undo)
            .expect_err("interrupted");

        assert_eq!(error, AreaError::Interrupted, "{step:?}");
        world.data().recover().expect("recover");
        drop(world.open());
        let reverted = matches!(step, Step::OldMoved | Step::NewMoved | Step::Finished);
        assert_eq!(
            world.contents(),
            if reverted { current.clone() } else { backed_up.clone() }
        );
        let kept = world.data().previous().expect("previous");
        assert_eq!(kept, [if reverted { undo } else { previous }], "{step:?}");
    }
}

fn child(test: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().expect("test binary"));
    command.args(["--exact", test, "--nocapture"]).stdout(Stdio::null());
    command
}

fn wait_for(path: &Path, process: &mut Child) {
    let limit = Instant::now() + Duration::from_secs(60);
    while !path.exists() {
        assert!(process.try_wait().expect("child").is_none(), "child ended early");
        assert!(Instant::now() < limit, "child did not reach the step");
        thread::sleep(Duration::from_millis(10));
    }
}

fn park(marker: &Path) -> ! {
    fs::write(marker, "pronto").expect("marker");
    loop {
        thread::sleep(Duration::from_secs(1));
    }
}

#[test]
fn restaura_ate_o_passo_em_outro_processo() {
    let variable = |name| std::env::var_os(name).map(PathBuf::from);
    let (Some(root), Some(folder), Some(marker)) =
        (variable(CHILD_ROOT), variable(CHILD_STORE), variable(CHILD_MARKER))
    else {
        return;
    };
    let id: BackupId = std::env::var(CHILD_BACKUP).expect("backup").parse().expect("id");
    let wanted = std::env::var(CHILD_STEP).expect("step");
    let root = DataRoot::with_interrupt(
        root,
        Arc::new(move |step| {
            if format!("{step:?}") == wanted {
                park(&marker);
            }
            false
        }),
    );
    restore(&root, &folder, id).expect("restore");
}

#[test]
fn processo_encerrado_no_meio_da_troca_e_recuperado() {
    for step in STEPS {
        let (world, backed_up, current, id) = crashed();
        let marker = world.folder.join("marcador");
        let mut process = child("restaura_ate_o_passo_em_outro_processo")
            .env(CHILD_ROOT, &world.root)
            .env(CHILD_STORE, &world.folder)
            .env(CHILD_MARKER, &marker)
            .env(CHILD_BACKUP, id.to_string())
            .env(CHILD_STEP, format!("{step:?}"))
            .spawn()
            .expect("spawn");

        wait_for(&marker, &mut process);
        process.kill().expect("kill");
        process.wait().expect("wait");

        assert_recovered(&world, step, &backed_up, &current);
    }
}

#[test]
fn mantem_o_banco_aberto_em_outro_processo() {
    let Some(root) = std::env::var_os(CHILD_ROOT).map(PathBuf::from) else {
        return;
    };
    let Some(marker) = std::env::var_os(CHILD_MARKER).map(PathBuf::from) else {
        return;
    };
    let _database = Database::open_current(&DataRoot::new(root).database()).expect("open");
    park(&marker);
}

fn assert_refused_while_open(world: &World, id: BackupId, current: &Contents) {
    let error = restore(&world.data(), &world.folder, id).expect_err("in use");

    assert_eq!(error, RestoreError::Area(AreaError::InUse));
    assert!(error.to_string().contains("rodolfo-second-brain-mcp"), "{error}");
    assert!(!leftovers(world));
    assert_eq!(world.data().previous().expect("previous"), []);
    assert_eq!(&world.contents(), current);
}

#[test]
fn banco_aberto_por_outro_processo_impede_a_troca_sem_deixar_nada_pela_metade() {
    let world = seeded();
    let (backed_up, current, id) = set_of(&world);
    let marker = world.folder.join("marcador");
    let mut process = child("mantem_o_banco_aberto_em_outro_processo")
        .env(CHILD_ROOT, &world.root)
        .env(CHILD_MARKER, &marker)
        .spawn()
        .expect("spawn");
    wait_for(&marker, &mut process);

    let refused = std::panic::catch_unwind(|| assert_refused_while_open(&world, id, &current));
    process.kill().expect("kill");
    process.wait().expect("wait");
    refused.expect("refused");

    let held = world.open();
    assert_refused_while_open(&world, id, &current);
    drop(held);
    restore(&world.data(), &world.folder, id).expect("after closing");
    assert_eq!(world.contents(), backed_up);
}

#[test]
fn credenciais_e_modelos_nao_entram_no_backup() {
    const TOKEN: &str = "SENTINELA-TOKEN-7f3a9c";
    const MODEL: &str = "SENTINELA-MODELO-51be02";
    let world = seeded();
    let vault = InMemorySecretStore::default();
    vault
        .set("google/refresh_token", &Secret::new(TOKEN.to_owned()))
        .expect("secret");
    let models = world.root.join("models");
    fs::create_dir_all(&models).expect("models");
    fs::write(models.join("bge-m3.onnx"), MODEL).expect("model");
    fs::write(world.data().data().join(".env"), TOKEN).expect("stray");

    world.backup();

    let found = files(&world.folder);
    assert!(found.len() >= 6);
    for (name, bytes) in found {
        for sentinel in [TOKEN, MODEL] {
            let present = bytes
                .windows(sentinel.len())
                .any(|window| window == sentinel.as_bytes());
            assert!(!present, "{sentinel} em {name}");
        }
    }
    assert_eq!(
        vault.get("google/refresh_token").expect("get").expect("kept").expose(),
        TOKEN
    );
}

fn slowest_sync(path: &Path, done: &AtomicBool) -> Duration {
    let mut file = std::fs::File::create(path).expect("probe");
    let mut slowest = Duration::ZERO;
    while !done.load(Ordering::Relaxed) {
        let before = Instant::now();
        file.write_all(&[7; 4096]).expect("write");
        file.sync_all().expect("sync");
        slowest = slowest.max(before.elapsed());
    }
    slowest
}

#[test]
fn backup_durante_edicao() {
    let world = seeded();
    let database = world.open();
    world
        .sql()
        .execute_batch(
            "CREATE TABLE filler (body BLOB NOT NULL);
             WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < 12000)
             INSERT INTO filler SELECT randomblob(4000) FROM s;",
        )
        .expect("filler");
    let spaces_repository = database.spaces();
    let notes_repository = database.notes();
    let blobs = FsBlobStore::new(world.data().blobs());
    let generator = ids();
    let spaces = Spaces::new(&spaces_repository, &generator);
    let reach = SpacesReach(spaces);
    let notes = Notes::new(notes::Ports {
        repository: &notes_repository,
        reach: &reach,
        blobs: &blobs,
        clock: &SystemClock,
        ids: &generator,
    });
    let space: SpaceId = spaces.create(SpaceKind::Study, "Edição").expect("space").id;
    let draft = NoteDraft {
        title: "Viva",
        body: "versao 0",
        tags: &["versao 0"],
    };
    let note: NoteId = notes.create(space, draft).expect("note").id;
    let done = AtomicBool::new(false);
    let other = world.open();

    let (completed, edits, slowest, disk) = thread::scope(|scope| {
        let backup = scope.spawn(|| {
            let completed = take_backup_from(&snapshots(&world.data()), &world.data(), &world.folder, &other);
            done.store(true, Ordering::Relaxed);
            completed
        });
        let disk = scope.spawn(|| slowest_sync(&world.data().database().with_extension("probe"), &done));
        let mut slowest = Duration::ZERO;
        let mut edits = 0;
        let mut revision = 1;
        while !done.load(Ordering::Relaxed) {
            edits += 1;
            let mark = format!("versao {edits}");
            let tags = [mark.as_str()];
            let edit = NoteEdit {
                title: None,
                body: Some(&mark),
                tags: Some(&tags),
            };
            let before = Instant::now();
            revision = notes.save(note, revision, edit).expect("save").revision;
            slowest = slowest.max(before.elapsed());
        }
        (
            backup.join().expect("backup"),
            edits,
            slowest,
            disk.join().expect("probe"),
        )
    });
    // A save syncs a few times, so it may wait for a stalled disk, never for the backup.
    assert!(
        slowest < Duration::from_secs(2) + disk * 4,
        "edição bloqueada: {slowest:?}, com o disco em {disk:?}"
    );

    assert!(edits > 1);
    let copy = world.backup_path(completed.id).join("database.db");
    let copy = Connection::open_with_flags(copy, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).expect("copy");
    let check: String = copy
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .expect("integrity");
    assert_eq!(check, "ok");
    let (body, tag): (String, String) = copy
        .query_row(
            "SELECT body, tag FROM note JOIN note_tag ON note_id = id WHERE id = ?1",
            [note.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("note");
    assert_eq!(body, tag, "nota pela metade");
}

#[test]
fn as_perguntas_de_avaliacao_voltam_do_backup() {
    let world = world();
    let database = world.open();
    let space = Spaces::new(&database.spaces(), &ids())
        .create(SpaceKind::Study, "ML")
        .expect("study")
        .id;
    let question = Question {
        id: ids().next_id().to_string(),
        language: Language::Portuguese,
        space,
        text: "o que é posto?".to_owned(),
        expected: vec![SourceRef::note(NoteId::from(ids().next_id()))],
    };
    let run = Run {
        id: ids().next_id().to_string(),
        at: datetime!(2026-12-27 10:00 UTC),
        variants: ["words".to_owned(), "hybrid".to_owned()],
        model: None,
        rows: Vec::new(),
        difference: Interval {
            mean: 0.0,
            low: 0.0,
            high: 0.0,
        },
        skipped: 0,
        absent: 0,
    };
    database.evaluation().add(&question, run.at).expect("question");
    database.evaluation().record(&run).expect("run");
    drop(database);
    let id = world.backup();
    world.open().evaluation().remove(&question.id).expect("removed");

    restore(&world.data(), &world.folder, id).expect("restored");

    let restored = world.open().evaluation();
    assert_eq!(restored.questions(), Ok(vec![question]));
    assert_eq!(restored.runs(), Ok(vec![run]));
}
