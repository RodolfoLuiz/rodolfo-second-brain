#![cfg(test)]

use std::cell::Cell;

use backup::{
    BackupError, BackupId, BackupLog, BackupStore, Backups, BlobProblem, Completed, Destination, Entry, Failure, KEPT,
    Object, Ports, RunState, State, StoreError, catalog,
};
use kernel::{BlobStore, Sha256};
use testkit::{FakeClock, FakeSnapshotSource, InMemoryBackupLog, InMemoryBackupStore, InMemoryBlobs, SequentialIds};
use time::Duration;
use time::macros::{datetime, offset};

struct World {
    source: FakeSnapshotSource,
    blobs: InMemoryBlobs,
    store: InMemoryBackupStore,
    log: InMemoryBackupLog,
    clock: FakeClock,
    ids: SequentialIds,
}

impl World {
    fn new() -> Self {
        Self {
            source: FakeSnapshotSource::default(),
            blobs: InMemoryBlobs::default(),
            store: InMemoryBackupStore::default(),
            log: InMemoryBackupLog::default(),
            clock: FakeClock::new(datetime!(2026-03-01 12:00 UTC), offset!(UTC)),
            ids: SequentialIds::default(),
        }
    }

    fn content(&self, database: &str, blobs: &[&str]) -> Vec<Sha256> {
        let hashes: Vec<Sha256> = blobs
            .iter()
            .map(|blob| self.blobs.put(blob.as_bytes()).expect("blob"))
            .collect();
        self.source.set(database.as_bytes(), &hashes);
        hashes
    }

    fn run(&self) -> Result<Completed, BackupError> {
        self.run_unless(&|| false)
    }

    fn run_unless(&self, cancelled: &dyn Fn() -> bool) -> Result<Completed, BackupError> {
        self.clock.advance(Duration::hours(1));
        let ports = Ports {
            source: &self.source,
            blobs: &self.blobs,
            store: &self.store,
            log: &self.log,
            clock: &self.clock,
            ids: &self.ids,
        };
        Backups::new(ports, "0.1.0").run(cancelled)
    }

    fn entries(&self) -> Vec<Entry> {
        catalog(&self.store).expect("catalog")
    }

    fn complete(&self) -> Vec<BackupId> {
        self.entries()
            .into_iter()
            .filter(|entry| matches!(entry.state, State::Complete(_)))
            .map(|entry| entry.id)
            .collect()
    }

    fn stored_blobs(&self) -> Vec<Sha256> {
        let objects = self.store.objects();
        objects
            .keys()
            .filter_map(|object| match object {
                Object::Blob(hash) => Some(*hash),
                _ => None,
            })
            .collect()
    }

    fn states(&self) -> Vec<RunState> {
        self.log.runs().expect("runs").iter().map(|run| run.state).collect()
    }
}

#[test]
fn decimo_primeiro_backup() {
    let world = World::new();
    let mut done = Vec::new();
    for round in 0..KEPT {
        world.content(&format!("banco {round}"), &[&format!("imagem {round}")]);
        let completed = world.run().expect("backup");
        assert_eq!(completed.removed, []);
        done.push(completed.id);
    }
    assert_eq!(world.complete().len(), 10);
    let first_image = world.blobs.put(b"imagem 0").expect("blob");

    world.content("banco 10", &["imagem 10"]);
    let eleventh = world.run().expect("backup");

    assert_eq!(eleventh.removed, [done[0]]);
    assert_eq!(eleventh.removed_blobs, 1);
    let mut expected: Vec<BackupId> = done[1..].to_vec();
    expected.push(eleventh.id);
    expected.reverse();
    assert_eq!(world.complete(), expected);
    assert_eq!(world.entries().len(), 10);
    assert!(!world.stored_blobs().contains(&first_image));
    assert_eq!(world.stored_blobs().len(), 10);
}

#[test]
fn blob_vai_uma_vez_e_o_manifesto_vai_por_ultimo() {
    let world = World::new();
    let hashes = world.content("banco", &["livro"]);
    let first = world.run().expect("first");
    assert_eq!(first.uploaded_blobs, 1);
    let puts = world.store.puts();
    assert_eq!(
        puts,
        [
            Object::Intent(first.id),
            Object::Blob(hashes[0]),
            Object::Database(first.id),
            Object::Manifest(first.id),
        ]
    );
    assert_eq!(world.store.size(Object::Intent(first.id)), Ok(None));

    let second = world.run().expect("second");

    assert_eq!(second.uploaded_blobs, 0);
    assert!(!world.store.puts()[puts.len()..].contains(&Object::Blob(hashes[0])));
}

#[test]
fn envio_incompleto_nao_conta_nem_remove_outro() {
    let world = World::new();
    world.content("banco antigo", &["livro"]);
    for _ in 0..KEPT {
        world.run().expect("backup");
    }
    let before = world.complete();
    let targets: [fn(Object) -> bool; 3] = [
        |object| matches!(object, Object::Blob(_)),
        |object| matches!(object, Object::Database(_)),
        |object| matches!(object, Object::Manifest(_)),
    ];
    for (round, target) in targets.into_iter().enumerate() {
        world.content(&format!("banco novo {round}"), &[&format!("outro {round}")]);
        world.store.truncate_put(target);

        assert_eq!(world.run(), Err(BackupError::Verification), "{round}");

        world.store.heal();
        assert_eq!(world.complete(), before, "{round}");
        assert_eq!(world.entries().len(), before.len());
        assert_eq!(world.states().last(), Some(&RunState::Failed(Failure::Verification)));
    }
}

#[test]
fn falha_do_destino_e_relatada_e_pode_ser_tentada_de_novo() {
    for (error, failure, retryable) in [
        (StoreError::Full, Failure::Full, false),
        (StoreError::Transient, Failure::Destination, true),
        (StoreError::Unavailable, Failure::Destination, true),
        (StoreError::Disconnected, Failure::Destination, false),
        (StoreError::Mismatch, Failure::Verification, true),
    ] {
        let world = World::new();
        world.content("banco", &["livro"]);
        let kept = world.run().expect("first").id;
        world.content("banco 2", &["livro"]);
        world
            .store
            .fail_put(|object| matches!(object, Object::Database(_)), error.clone());

        let found = world.run().expect_err("failure");

        assert_eq!(found, BackupError::Store(error.clone()));
        assert_eq!(error.retryable(), retryable);
        assert_eq!(world.complete(), [kept]);
        assert_eq!(world.states()[1], RunState::Failed(failure));
        world.store.heal();
        world.run().expect("retry");
        assert_eq!(world.complete().len(), 2);
    }
}

#[test]
fn cancelar_durante_um_envio_conta_como_cancelado() {
    let world = World::new();
    world.content("banco", &["livro"]);
    let database = |object: &Object| matches!(object, Object::Database(_));
    world.store.fail_put(
        |object| matches!(object, Object::Database(_)),
        StoreError::Failed("cancelado".to_owned()),
    );

    let error = world
        .run_unless(&|| world.store.puts().iter().any(database))
        .expect_err("cancelled");

    assert_eq!(error, BackupError::Cancelled);
    assert_eq!(world.states(), [RunState::Failed(Failure::Cancelled)]);
}

#[test]
fn blob_ausente_na_origem_e_relatado_e_o_backup_nao_conclui() {
    let world = World::new();
    let present = world.content("banco", &["livro"]);
    let missing = Sha256::from_bytes([9; 32]);
    world.source.set(b"banco", &[present[0], missing]);

    let error = world.run().expect_err("missing blob");

    assert_eq!(error, BackupError::Blobs(vec![BlobProblem::Missing(missing)]));
    assert_eq!(world.store.objects().len(), 0);
    assert_eq!(world.states(), [RunState::Failed(Failure::Blobs)]);
}

#[test]
fn blob_alterado_no_destino_e_enviado_de_novo() {
    let world = World::new();
    let hashes = world.content("banco", &["livro"]);
    world.run().expect("first");
    world.store.set(Object::Blob(hashes[0]), b"estragado".to_vec());

    let second = world.run().expect("second");

    assert_eq!(second.uploaded_blobs, 1);
    assert_eq!(world.store.objects()[&Object::Blob(hashes[0])], b"livro");
}

#[test]
fn manifesto_ilegivel_nao_conta_e_impede_apagar_arquivos() {
    let world = World::new();
    world.content("banco", &["antigo"]);
    let damaged = world.run().expect("first").id;
    world.store.set(Object::Manifest(damaged), b"{".to_vec());
    world.content("banco", &["novo"]);
    let mut removed_blobs = 0;
    let mut last = None;
    for _ in 0..=KEPT {
        let completed = world.run().expect("backup");
        removed_blobs += completed.removed_blobs;
        last = Some(completed);
    }

    assert_eq!(removed_blobs, 0);
    assert_eq!(last.expect("run").unreadable, 1);
    assert_eq!(world.complete().len(), KEPT);
    assert!(!world.complete().contains(&damaged));
    assert!(world.entries().iter().any(|entry| entry.id == damaged));
}

fn abandon(world: &World, id: BackupId, blob: &str) -> Sha256 {
    let completed = world.complete()[0];
    let hash = world.blobs.put(blob.as_bytes()).expect("blob");
    let manifest = world.store.objects()[&Object::Manifest(completed)].clone();
    let mut manifest = backup::Manifest::decode(&manifest).expect("manifest");
    manifest.blobs = vec![backup::FileEntry {
        sha256: hash,
        size: blob.len() as u64,
    }];
    world.store.set(Object::Intent(id), manifest.encode());
    world.store.set(Object::Blob(hash), blob.as_bytes().to_vec());
    hash
}

#[test]
fn backup_em_andamento_protege_os_seus_arquivos_ate_ficar_abandonado() {
    let world = World::new();
    world.content("banco", &["livro"]);
    world.run().expect("first");
    let other = BackupId::from(kernel::UuidV7::from_parts(999, [7; 10]));
    let hash = abandon(&world, other, "de outro computador");

    let soon = world.run().expect("soon");

    assert_eq!(soon.removed_blobs, 0);
    assert!(world.stored_blobs().contains(&hash));

    world.clock.advance(Duration::days(8));
    let later = world.run().expect("later");

    assert_eq!(later.removed_blobs, 1);
    assert!(!world.stored_blobs().contains(&hash));
    assert!(world.entries().iter().all(|entry| entry.id != other));
}

#[test]
fn banco_truncado_no_destino_e_guardado_e_nao_conta() {
    let world = World::new();
    world.content("banco", &["livro"]);
    let damaged = world.run().expect("first").id;
    world.store.set(Object::Database(damaged), b"b".to_vec());
    world.clock.advance(Duration::days(30));

    let next = world.run().expect("next");

    assert_eq!(world.complete(), [next.id]);
    assert!(world.store.objects().contains_key(&Object::Manifest(damaged)));
}

#[test]
fn cancelamento_nao_deixa_backup_parcial() {
    let world = World::new();
    world.content("banco", &["a", "b", "c"]);
    let calls = Cell::new(0);

    let error = world
        .run_unless(&|| {
            calls.set(calls.get() + 1);
            calls.get() > 2
        })
        .expect_err("cancelled");

    assert_eq!(error, BackupError::Cancelled);
    assert_eq!(world.entries(), []);
    assert_eq!(world.states(), [RunState::Failed(Failure::Cancelled)]);
}

#[test]
fn destino_ocupado_recusa_um_segundo_backup() {
    let world = World::new();
    world.content("banco", &[]);
    let held = world.store.lock().expect("lock");

    assert_eq!(world.run(), Err(BackupError::Store(StoreError::Busy)));
    assert_eq!(world.states(), []);
    drop(held);
    world.run().expect("free");
}

#[test]
fn execucao_abandonada_vira_interrompida() {
    let world = World::new();
    world.content("banco", &[]);
    let orphan = BackupId::from(kernel::UuidV7::from_parts(5, [5; 10]));
    world
        .log
        .begin(orphan, Destination::Folder, datetime!(2026-03-01 00:00 UTC))
        .expect("begin");

    world.run().expect("backup");

    assert_eq!(
        world.states(),
        [RunState::Failed(Failure::Interrupted), RunState::Completed]
    );
    let done = world.log.last_completed(Destination::Folder).expect("last");
    assert_eq!(done, Some(datetime!(2026-03-01 13:00 UTC)));
}
