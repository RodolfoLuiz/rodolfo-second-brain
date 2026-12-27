#![cfg(test)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use adapter_system::FolderStore;
use backup::{BackupId, BackupStore, Object, Payload, ReadFailed, StoreError, digest};
use kernel::UuidV7;
use tempfile::TempDir;
use testkit::backup_store_contract;

fn store() -> (impl Fn() -> FolderStore, TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().to_owned();
    (move || FolderStore::new(root.clone()), dir)
}

backup_store_contract!(store());

fn id() -> BackupId {
    BackupId::from(UuidV7::from_parts(1, [1; 10]))
}

struct Breaks;

impl Payload for Breaks {
    fn size(&self) -> u64 {
        8
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ReadFailed> {
        if offset > 0 {
            return Err(ReadFailed("queda simulada".to_owned()));
        }
        buffer[0] = b'x';
        Ok(1)
    }
}

fn files(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root).expect("dir") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push(path);
        }
    }
    found.sort();
    found
}

#[test]
fn layout_no_disco() {
    let (open, dir) = store();
    let bytes = b"conteudo".to_vec();
    let hash = digest(&bytes).expect("digest");

    for object in [Object::Blob(hash), Object::Database(id()), Object::Manifest(id())] {
        open().put(object, &bytes).expect("put");
    }

    let base = dir.path().join("rodolfo-second-brain-backup");
    assert!(base.join("blobs").join(hash.to_string()).is_file());
    let folder = base.join("backups").join(id().to_string());
    assert!(folder.join("database.db").is_file());
    assert!(folder.join("manifest.json").is_file());
}

#[test]
fn escrita_interrompida_nao_deixa_parcial_nem_troca_o_anterior() {
    let (open, dir) = store();
    let store = open();
    let object = Object::Database(id());
    store.put(object, &b"anterior".to_vec()).expect("put");
    let before = files(dir.path());

    assert!(store.put(object, &Breaks).is_err());
    assert!(store.put(Object::Manifest(id()), &Breaks).is_err());

    assert_eq!(files(dir.path()), before);
    assert_eq!(store.size(object).expect("size"), Some(8));
    let mut bytes = [0; 8];
    store.read(object, 0, &mut bytes).expect("read");
    assert_eq!(&bytes, b"anterior");
}

#[test]
fn sobra_de_escrita_nao_e_objeto_e_sai_no_proximo_backup() {
    let (open, dir) = store();
    let store = open();
    store.put(Object::Database(id()), &b"banco".to_vec()).expect("put");
    let folder = dir
        .path()
        .join("rodolfo-second-brain-backup/backups")
        .join(id().to_string());
    let leftover = folder.join("manifest.json.1.0.partial");
    fs::write(&leftover, "meio").expect("leftover");
    fs::write(folder.join("alheio.txt"), "do usuario").expect("foreign");

    assert_eq!(store.list().expect("list"), [Object::Database(id())]);
    store.lock().expect("lock");

    assert!(!leftover.exists());
    assert!(folder.join("alheio.txt").exists());
}

#[test]
fn pasta_removida_nao_e_recriada() {
    let (_, dir) = store();
    let chosen = dir.path().join("pendrive");
    fs::create_dir(&chosen).expect("chosen");
    let store = FolderStore::new(chosen.clone());
    store.put(Object::Database(id()), &b"banco".to_vec()).expect("put");
    fs::remove_dir_all(&chosen).expect("unplug");

    assert!(matches!(store.lock(), Err(StoreError::Unavailable)));
    assert_eq!(store.list(), Err(StoreError::Unavailable));
    assert_eq!(
        store.put(Object::Database(id()), &b"banco".to_vec()),
        Err(StoreError::Unavailable)
    );
    assert_eq!(store.size(Object::Database(id())), Err(StoreError::Unavailable));
    assert!(!chosen.exists());
}

fn icacls(path: &Path, arguments: &[&str]) {
    let status = Command::new("icacls")
        .arg(path)
        .args(arguments)
        .stdout(std::process::Stdio::null())
        .status()
        .expect("icacls");
    assert!(status.success());
}

#[test]
fn pasta_somente_leitura_e_relatada() {
    let (open, dir) = store();
    let store = open();
    store.put(Object::Database(id()), &b"banco".to_vec()).expect("put");
    let everyone = "*S-1-1-0";
    icacls(dir.path(), &["/deny", &format!("{everyone}:(OI)(CI)(WD,AD)")]);

    let replaced = store.put(Object::Database(id()), &b"outro".to_vec());
    let created = store.put(Object::Manifest(id()), &b"novo".to_vec());
    let listed = store.list();
    icacls(dir.path(), &["/remove:d", everyone]);

    assert_eq!(replaced, Err(StoreError::Denied));
    assert_eq!(created, Err(StoreError::Denied));
    assert_eq!(listed, Ok(vec![Object::Database(id())]));
}
