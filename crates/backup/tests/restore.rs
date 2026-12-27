#![cfg(test)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use backup::{
    AreaError, BackupId, Backups, CheckError, DatabaseCheck, Inspected, Item, Object, Payload, Ports, RestoreArea,
    RestoreError, Restorer, Staging, StoreError, read_all,
};
use kernel::{BlobStore, Sha256, UuidV7};
use testkit::{FakeClock, FakeSnapshotSource, InMemoryBackupLog, InMemoryBackupStore, InMemoryBlobs, SequentialIds};
use time::macros::{datetime, offset};

type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;
type Committed = Arc<Mutex<Option<BTreeMap<String, Vec<u8>>>>>;

#[derive(Default)]
struct Area {
    staged: Files,
    committed: Committed,
    path: PathBuf,
}

struct Staged {
    staged: Files,
    committed: Committed,
    path: PathBuf,
}

impl RestoreArea for Area {
    fn begin(&self, _id: BackupId) -> Result<Box<dyn Staging>, AreaError> {
        self.staged.lock().expect("staged").clear();
        Ok(Box::new(Staged {
            staged: self.staged.clone(),
            committed: self.committed.clone(),
            path: self.path.clone(),
        }))
    }
}

impl Staging for Staged {
    fn write(&self, item: Item, source: &dyn Payload) -> Result<Box<dyn Payload>, AreaError> {
        let bytes = read_all(source).map_err(|error| AreaError::Failed(error.0))?;
        self.staged
            .lock()
            .expect("staged")
            .insert(format!("{item:?}"), bytes.clone());
        Ok(Box::new(bytes))
    }

    fn database(&self) -> &Path {
        &self.path
    }

    fn commit(self: Box<Self>) -> Result<Option<BackupId>, AreaError> {
        *self.committed.lock().expect("committed") = Some(self.staged.lock().expect("staged").clone());
        Ok(None)
    }
}

struct Check {
    found: Result<Inspected, CheckError>,
}

impl DatabaseCheck for Check {
    fn supported(&self) -> u32 {
        4
    }

    fn inspect(&self, _database: &Path) -> Result<Inspected, CheckError> {
        self.found.clone()
    }

    fn prepare(&self, _database: &Path) -> Result<(), CheckError> {
        Ok(())
    }
}

struct World {
    store: InMemoryBackupStore,
    area: Area,
    blobs: Vec<Sha256>,
    id: BackupId,
}

fn world() -> World {
    let store = InMemoryBackupStore::default();
    let blobs = InMemoryBlobs::default();
    let hashes = vec![blobs.put(b"livro").expect("blob"), blobs.put(b"imagem").expect("blob")];
    let source = FakeSnapshotSource::default();
    source.set(b"banco", &hashes);
    let ports = Ports {
        source: &source,
        blobs: &blobs,
        store: &store,
        log: &InMemoryBackupLog::default(),
        clock: &FakeClock::new(datetime!(2026-03-01 12:00 UTC), offset!(UTC)),
        ids: &SequentialIds::default(),
    };
    let id = Backups::new(ports, "0.1.0").run(&|| false).expect("backup").id;
    World {
        store,
        area: Area::default(),
        blobs: hashes,
        id,
    }
}

impl World {
    fn restore(&self, check: &Check) -> Result<(), RestoreError> {
        let ids = SequentialIds::default();
        let restorer = Restorer {
            store: &self.store,
            area: &self.area,
            database: check,
            ids: &ids,
        };
        restorer.prepare(self.id)?.apply()?;
        Ok(())
    }

    fn sound(&self) -> Check {
        Check {
            found: Ok(Inspected {
                schema_version: 4,
                blobs: self.blobs.iter().copied().collect(),
            }),
        }
    }

    fn committed(&self) -> bool {
        self.area.committed.lock().expect("committed").is_some()
    }
}

#[test]
fn restaura_banco_e_arquivos_citados() {
    let world = world();

    world.restore(&world.sound()).expect("restore");

    let committed = world.area.committed.lock().expect("lock").clone().expect("committed");
    assert_eq!(committed.len(), 3);
    assert_eq!(committed["Database"], b"banco");
}

#[test]
fn arquivo_alterado_ou_faltando_e_recusado_antes_da_troca() {
    let cases: [fn(&World); 5] = [
        |world| world.store.set(Object::Database(world.id), b"bancx".to_vec()),
        |world| world.store.set(Object::Database(world.id), b"banco e mais".to_vec()),
        |world| world.store.set(Object::Blob(world.blobs[0]), b"livrx".to_vec()),
        |world| world.store.set(Object::Blob(world.blobs[1]), b"imagem!".to_vec()),
        |world| world.store.delete(Object::Blob(world.blobs[1])),
    ];
    for (round, damage) in cases.into_iter().enumerate() {
        let world = world();
        damage(&world);

        let found = world.restore(&world.sound());

        assert!(
            matches!(found, Err(RestoreError::Corrupt(_) | RestoreError::NotComplete)),
            "{round}: {found:?}"
        );
        assert!(!world.committed(), "{round}");
    }
}

#[test]
fn backup_sem_manifesto_ou_sem_banco_nao_e_restaurado() {
    let cases: [fn(&World); 2] = [
        |world| world.store.delete(Object::Manifest(world.id)),
        |world| world.store.delete(Object::Database(world.id)),
    ];
    for damage in cases {
        let world = world();
        damage(&world);

        assert_eq!(world.restore(&world.sound()), Err(RestoreError::NotComplete));
        assert!(!world.committed());
    }
    let world = world();
    let unknown = Restorer {
        store: &world.store,
        area: &world.area,
        database: &world.sound(),
        ids: &SequentialIds::default(),
    };
    let other = BackupId::from(UuidV7::from_parts(42, [1; 10]));
    assert!(matches!(unknown.prepare(other), Err(RestoreError::NotComplete)));
}

#[test]
fn banco_que_nao_confere_com_o_manifesto_e_recusado() {
    let world = world();
    let cited: BTreeSet<Sha256> = world.blobs.iter().copied().collect();
    let mut more = cited.clone();
    more.insert(Sha256::from_bytes([3; 32]));
    let cases = [
        Ok(Inspected {
            schema_version: 3,
            blobs: cited,
        }),
        Ok(Inspected {
            schema_version: 4,
            blobs: more,
        }),
        Ok(Inspected {
            schema_version: 4,
            blobs: BTreeSet::new(),
        }),
        Err(CheckError::Integrity),
    ];
    for found in cases {
        assert!(world.restore(&Check { found }).is_err());
        assert!(!world.committed());
    }
}

#[test]
fn destino_fora_do_ar_e_relatado() {
    let world = world();
    world.store.delete(Object::Blob(world.blobs[0]));

    let error = world.restore(&world.sound()).expect_err("missing");

    assert_ne!(error, RestoreError::Store(StoreError::Full));
    assert!(error.to_string().contains("dados atuais não mudaram"), "{error}");
}
