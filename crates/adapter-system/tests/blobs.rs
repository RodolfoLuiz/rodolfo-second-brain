#![cfg(test)]

use std::fs;
use std::path::PathBuf;

use adapter_system::FsBlobStore;
use kernel::{BlobError, BlobStore};
use tempfile::TempDir;
use testkit::blob_store_contract;

fn store() -> (impl Fn() -> FsBlobStore, TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("blobs");
    (move || FsBlobStore::new(path.clone()), dir)
}

blob_store_contract!(store());

fn files(dir: &TempDir) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir.path().join("blobs")).expect("blobs");
    entries.map(|entry| entry.expect("entry").path()).collect()
}

#[test]
fn imagem_repetida_e_guardada_uma_vez_sem_sobras() {
    let (open, dir) = store();

    let hash = open().put(b"abc").expect("put");
    open().put(b"abc").expect("again");

    let expected = dir.path().join("blobs").join(hash.to_string());
    assert_eq!(files(&dir), vec![expected]);
}

#[test]
fn leitura_confere_o_hash_e_nova_gravacao_repara() {
    let (open, dir) = store();
    let hash = open().put(b"abc").expect("put");
    fs::write(&files(&dir)[0], b"ab").expect("corrupt");

    assert_eq!(open().get(hash), Err(BlobError::Corrupt));

    open().put(b"abc").expect("repair");
    assert_eq!(open().get(hash).expect("get"), b"abc");
    assert_eq!(files(&dir).len(), 1);
}

#[test]
fn falha_de_gravacao_e_informada() {
    let dir = tempfile::tempdir().expect("tempdir");
    let blocker = dir.path().join("blobs");
    fs::write(&blocker, b"").expect("file");

    let refused = FsBlobStore::new(blocker).put(b"abc");

    assert!(matches!(refused, Err(BlobError::Storage(_))), "{refused:?}");
}
