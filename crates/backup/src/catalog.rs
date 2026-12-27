use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use kernel::Sha256;

use crate::manifest::MAX_MANIFEST_BYTES;
use crate::{BackupId, BackupStore, Manifest, ManifestError, Object, StoreError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Complete(Manifest),
    Incomplete(Manifest),
    Damaged(Manifest),
    Unreadable(Option<ManifestError>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: BackupId,
    pub state: State,
}

impl State {
    pub fn manifest(&self) -> Option<&Manifest> {
        match self {
            Self::Complete(manifest) | Self::Incomplete(manifest) | Self::Damaged(manifest) => Some(manifest),
            Self::Unreadable(_) => None,
        }
    }

    pub(crate) fn cited(&self) -> Option<BTreeSet<Sha256>> {
        self.manifest()
            .map(|manifest| manifest.blobs.iter().map(|blob| blob.sha256).collect())
    }
}

pub(crate) fn read_object(store: &dyn BackupStore, object: Object, size: u64) -> Result<Vec<u8>, StoreError> {
    let mut bytes = vec![0; usize::try_from(size).map_err(|_| StoreError::Failed("arquivo grande".to_owned()))?];
    let mut filled = 0;
    while filled < bytes.len() {
        let count = store.read(object, filled as u64, &mut bytes[filled..])?;
        if count == 0 {
            bytes.truncate(filled);
            break;
        }
        filled += count;
    }
    Ok(bytes)
}

pub(crate) fn read_manifest(
    store: &dyn BackupStore,
    object: Object,
) -> Result<Option<Result<Manifest, ManifestError>>, StoreError> {
    let Some(size) = store.size(object)? else {
        return Ok(None);
    };
    if size > MAX_MANIFEST_BYTES {
        return Ok(Some(Err(ManifestError::TooLarge)));
    }
    Ok(Some(Manifest::decode(&read_object(store, object, size)?)))
}

fn state(store: &dyn BackupStore, id: BackupId) -> Result<State, StoreError> {
    if let Some(read) = read_manifest(store, Object::Manifest(id))? {
        let manifest = match read {
            Ok(manifest) => manifest,
            Err(error) => return Ok(State::Unreadable(Some(error))),
        };
        return Ok(match store.size(Object::Database(id))? {
            None => State::Incomplete(manifest),
            Some(size) if size == manifest.database.size => State::Complete(manifest),
            Some(_) => State::Damaged(manifest),
        });
    }
    Ok(match read_manifest(store, Object::Intent(id))? {
        Some(Ok(manifest)) => State::Incomplete(manifest),
        Some(Err(error)) => State::Unreadable(Some(error)),
        None => State::Unreadable(None),
    })
}

pub fn catalog(store: &dyn BackupStore) -> Result<Vec<Entry>, StoreError> {
    let ids: BTreeSet<BackupId> = store
        .list()?
        .into_iter()
        .filter_map(|object| match object {
            Object::Blob(_) => None,
            Object::Database(id) | Object::Intent(id) | Object::Manifest(id) => Some(id),
        })
        .collect();
    let mut entries = BTreeMap::new();
    for id in ids {
        let state = state(store, id)?;
        let created_at = state.manifest().map(|manifest| manifest.created_at);
        entries.insert(Reverse((created_at, id)), Entry { id, state });
    }
    Ok(entries.into_values().collect())
}
