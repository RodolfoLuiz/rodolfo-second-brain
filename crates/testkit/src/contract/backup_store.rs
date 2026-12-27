use backup::{BackupId, BackupStore, Object, ObjectInfo, StoreError, digest};
use kernel::{IdGenerator, UuidV7};

use crate::SequentialIds;

type Outcome = Result<(), StoreError>;

#[macro_export]
macro_rules! backup_store_contract {
    ($store:expr) => {
        $crate::backup_store_contract!(
            @cases $store;
            guarda_informa_e_le_por_posicao,
            objeto_ausente,
            lista_todos_os_tipos,
            substitui_e_remove_sem_erro_repetido,
            um_backup_por_vez
        );
    };
    (@cases $store:expr; $($case:ident),+) => {$(
        #[test]
        fn $case() -> Result<(), ::backup::StoreError> {
            let (open, _guard) = $store;
            $crate::contract::backup_store::$case(&open)
        }
    )+};
}

fn id(ids: &SequentialIds) -> BackupId {
    let next: UuidV7 = ids.next_id();
    BackupId::from(next)
}

fn blob(bytes: &[u8]) -> (Object, Vec<u8>) {
    let Ok(hash) = digest(&bytes.to_vec()) else {
        panic!("digest");
    };
    (Object::Blob(hash), bytes.to_vec())
}

pub fn guarda_informa_e_le_por_posicao<S: BackupStore>(open: &dyn Fn() -> S) -> Outcome {
    let store = open();
    let database = Object::Database(id(&SequentialIds::default()));
    let bytes: Vec<u8> = (0..3_000_000_u32).map(|n| (n % 251) as u8).collect();

    store.put(database, &bytes)?;

    let reopened = open();
    let Ok(sha256) = digest(&bytes) else {
        panic!("digest");
    };
    let size = bytes.len() as u64;
    assert_eq!(reopened.size(database)?, Some(size));
    assert_eq!(reopened.info(database)?, Some(ObjectInfo { size, sha256 }));
    let mut tail = [0; 16];
    let count = reopened.read(database, size - 4, &mut tail)?;
    assert_eq!(&tail[..count], &bytes[bytes.len() - 4..]);
    assert_eq!(reopened.read(database, size, &mut tail)?, 0);
    Ok(())
}

pub fn objeto_ausente<S: BackupStore>(open: &dyn Fn() -> S) -> Outcome {
    let store = open();
    let missing = Object::Manifest(id(&SequentialIds::default()));

    assert_eq!(store.size(missing)?, None);
    assert_eq!(store.info(missing)?, None);
    assert_eq!(store.read(missing, 0, &mut [0; 4]), Err(StoreError::Missing));
    assert_eq!(store.list()?, []);
    Ok(())
}

pub fn lista_todos_os_tipos<S: BackupStore>(open: &dyn Fn() -> S) -> Outcome {
    let store = open();
    let ids = SequentialIds::default();
    let (first, second) = (id(&ids), id(&ids));
    let (stored, bytes) = blob(b"imagem sintetica");
    let mut objects = vec![
        stored,
        Object::Database(first),
        Object::Intent(second),
        Object::Manifest(first),
    ];
    for object in &objects {
        store.put(*object, &bytes)?;
    }

    let mut found = open().list()?;

    found.sort();
    objects.sort();
    assert_eq!(found, objects);
    Ok(())
}

pub fn substitui_e_remove_sem_erro_repetido<S: BackupStore>(open: &dyn Fn() -> S) -> Outcome {
    let store = open();
    let (object, bytes) = blob(b"livro");
    store.put(object, &b"meio".to_vec())?;
    store.put(object, &bytes)?;
    assert_eq!(store.size(object)?, Some(bytes.len() as u64));

    store.remove(object)?;
    store.remove(object)?;

    assert_eq!(store.size(object)?, None);
    assert_eq!(store.list()?, []);
    Ok(())
}

pub fn um_backup_por_vez<S: BackupStore>(open: &dyn Fn() -> S) -> Outcome {
    let store = open();
    let held = store.lock()?;

    assert!(matches!(store.lock(), Err(StoreError::Busy)));

    drop(held);
    store.lock()?;
    Ok(())
}
