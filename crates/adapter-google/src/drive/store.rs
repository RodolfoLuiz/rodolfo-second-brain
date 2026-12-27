use std::collections::BTreeSet;
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use backup::{BackupId, BackupStore, Destination, Object, ObjectInfo, Payload, StoreError, StoreLock, digest};
use kernel::{Clock, Sha256};
use serde_json::json;
use sha2::Digest;

use super::api::{APP_PROPERTY, APP_QUERY, Api, FOLDER_MIME, KEY_PROPERTY, Remote, Wait, pause};
use super::lease::{self, Held, Lease};
use super::upload::{MAX_SESSIONS, Sent, Start, Upload, initiate};
use crate::retry::Backoff;
use crate::{Cancellation, GoogleAuth};

pub const FOLDER_NAME: &str = "rodolfo-second-brain-backup";

const FOLDER_KEY: &str = "folder";
const CHUNK: usize = 8 << 20;
const HASH_CHECKS: u32 = 3;

#[derive(Default)]
struct Cache {
    folder: Option<String>,
    known: HashMap<Object, Remote>,
    // What this process wrote, so a listing that lags behind does not hide it.
    written: BTreeSet<Object>,
    sessions: HashMap<(Object, Sha256), String>,
    lease: Option<Lease>,
}

#[derive(Clone)]
pub struct DriveStore {
    api: Api,
    chunk: usize,
    cancel: Cancellation,
    cache: Arc<Mutex<Cache>>,
    held: Arc<AtomicBool>,
}

impl fmt::Debug for DriveStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DriveStore").finish_non_exhaustive()
    }
}

fn key(object: Object) -> String {
    match object {
        Object::Blob(hash) => format!("blob:{hash}"),
        Object::Database(id) => format!("database:{id}"),
        Object::Intent(id) => format!("intent:{id}"),
        Object::Manifest(id) => format!("manifest:{id}"),
    }
}

fn name(object: Object) -> String {
    match object {
        Object::Blob(hash) => format!("blob-{hash}"),
        Object::Database(id) => format!("{id}-database.db"),
        Object::Intent(id) => format!("{id}-intent.json"),
        Object::Manifest(id) => format!("{id}-manifest.json"),
    }
}

fn object(key: &str) -> Option<Object> {
    let (kind, value) = key.split_once(':')?;
    let id = || value.parse::<BackupId>().ok();
    match kind {
        "blob" => value.parse().ok().map(Object::Blob),
        "database" => id().map(Object::Database),
        "intent" => id().map(Object::Intent),
        "manifest" => id().map(Object::Manifest),
        _ => None,
    }
}

impl DriveStore {
    pub fn new(auth: GoogleAuth, clock: Arc<dyn Clock>, wait: Arc<dyn Wait>) -> Self {
        Self {
            api: Api::new(auth, clock, wait),
            chunk: CHUNK,
            cancel: Cancellation::default(),
            cache: Arc::default(),
            held: Arc::default(),
        }
    }

    pub fn with_chunk_size(mut self, bytes: usize) -> Self {
        const UNIT: usize = 256 * 1024;
        self.chunk = bytes.max(UNIT) / UNIT * UNIT;
        self
    }

    // Stops uploads only: cleanup and release of the lock still run.
    pub fn with_cancellation(mut self, cancel: Cancellation) -> Self {
        self.cancel = cancel;
        self
    }

    fn cache(&self) -> MutexGuard<'_, Cache> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn copies(&self, object: Object) -> Result<Vec<Remote>, StoreError> {
        let query = format!(
            "appProperties has {{ key='{KEY_PROPERTY}' and value='{}' }} and {APP_QUERY}",
            key(object)
        );
        let mut found = self.api.search(&query, None)?;
        found.sort_by(|one, other| {
            let intact = |remote: &Remote| matches!(object, Object::Blob(hash) if remote.sha256 == Some(hash));
            (intact(other), &other.created, &other.id).cmp(&(intact(one), &one.created, &one.id))
        });
        Ok(found)
    }

    fn lookup(&self, object: Object) -> Result<Option<Remote>, StoreError> {
        let known = self.cache().known.get(&object).map(|remote| remote.id.clone());
        if let Some(id) = known {
            match self.api.get(&id, None)? {
                Some(remote) if !remote.trashed && remote.key == key(object) => return Ok(Some(remote)),
                _ => self.forget(object),
            }
        }
        let found = self.copies(object)?.into_iter().next();
        if let Some(remote) = &found {
            self.cache().known.insert(object, remote.clone());
        }
        Ok(found)
    }

    fn forget(&self, object: Object) {
        let mut cache = self.cache();
        cache.known.remove(&object);
        cache.written.remove(&object);
    }

    fn folder(&self) -> Result<String, StoreError> {
        let cancel = None;
        let cached = self.cache().folder.clone();
        if let Some(id) = cached
            && self.api.get(&id, cancel)?.is_some_and(|folder| !folder.trashed)
        {
            return Ok(id);
        }
        let query = format!(
            "appProperties has {{ key='{KEY_PROPERTY}' and value='{FOLDER_KEY}' }} and mimeType = '{FOLDER_MIME}' \
             and {APP_QUERY}"
        );
        let found = self.api.search(&query, cancel)?;
        let oldest = found
            .into_iter()
            .min_by(|one, other| (&one.created, &one.id).cmp(&(&other.created, &other.id)));
        let id = match oldest {
            Some(folder) => folder.id,
            None => {
                let metadata = json!({
                    "name": FOLDER_NAME,
                    "mimeType": FOLDER_MIME,
                    "appProperties": {APP_PROPERTY.0: APP_PROPERTY.1, KEY_PROPERTY: FOLDER_KEY},
                });
                self.api.create(&metadata, cancel)?.id
            }
        };
        self.cache().folder = Some(id.clone());
        Ok(id)
    }

    fn keep_lease(&self) -> Result<(), StoreError> {
        let Some(mut lease) = self.cache().lease.clone() else {
            return Ok(());
        };
        lease::renew(&self.api, &mut lease)?;
        self.cache().lease = Some(lease);
        Ok(())
    }

    fn upload(&self, object: Object, payload: &dyn Payload, sha256: Sha256) -> Result<Remote, StoreError> {
        let upload = Upload {
            api: &self.api,
            payload,
            chunk: self.chunk,
            cancel: &self.cancel,
        };
        let session_key = (object, sha256);
        for _ in 0..MAX_SESSIONS {
            let saved = self.cache().sessions.get(&session_key).cloned();
            let resumed = saved.is_some();
            let session = match saved {
                Some(session) => session,
                None => {
                    let metadata = json!({
                        "name": name(object),
                        "parents": [self.folder()?],
                        "appProperties": {APP_PROPERTY.0: APP_PROPERTY.1, KEY_PROPERTY: key(object)},
                    });
                    match initiate(&self.api, &metadata, payload.size(), &self.cancel)? {
                        Start::Session(session) => session,
                        Start::FolderGone => {
                            self.cache().folder = None;
                            continue;
                        }
                    }
                }
            };
            self.cache().sessions.insert(session_key, session.clone());
            match upload.drive(&session, resumed, &|| self.keep_lease()) {
                Ok(Sent::Done(remote)) => {
                    self.cache().sessions.remove(&session_key);
                    return Ok(*remote);
                }
                Ok(Sent::Expired) => {
                    self.cache().sessions.remove(&session_key);
                }
                Err(error @ (StoreError::Unavailable | StoreError::Transient)) => return Err(error),
                Err(error) => {
                    self.cache().sessions.remove(&session_key);
                    return Err(error);
                }
            }
        }
        Err(StoreError::Transient)
    }

    fn verified(&self, mut remote: Remote) -> Result<Option<ObjectInfo>, StoreError> {
        let mut backoff = Backoff::default();
        for _ in 0..HASH_CHECKS {
            if remote.sha256.is_some() {
                break;
            }
            pause(&mut backoff, &*self.api.wait, StoreError::Transient, None)?;
            match self.api.get(&remote.id, None)? {
                Some(found) => remote = found,
                None => return Ok(None),
            }
        }
        let size = remote.size.ok_or(StoreError::Transient)?;
        let sha256 = match remote.sha256 {
            Some(sha256) => sha256,
            None => match self.hash_content(&remote.id, size)? {
                Some(sha256) => sha256,
                None => return Ok(None),
            },
        };
        Ok(Some(ObjectInfo { size, sha256 }))
    }

    fn hash_content(&self, id: &str, size: u64) -> Result<Option<Sha256>, StoreError> {
        let mut hasher = sha2::Sha256::new();
        let mut buffer = vec![0; self.chunk];
        let mut offset = 0;
        while offset < size {
            match self.api.download(id, offset, &mut buffer, None)? {
                None => return Ok(None),
                Some(0) => break,
                Some(count) => {
                    hasher.update(&buffer[..count]);
                    offset += count as u64;
                }
            }
        }
        Ok(Some(Sha256::from_bytes(hasher.finalize().into())))
    }

    fn remember(&self, object: Object, remote: Remote) {
        let mut cache = self.cache();
        cache.known.insert(object, remote);
        cache.written.insert(object);
    }

    // A copy left behind is harmless: the one that counts is chosen the same way every time.
    fn discard_others(&self, copies: &[Remote], kept: &str) {
        for copy in copies.iter().filter(|copy| copy.id != kept) {
            let _ = self.api.delete(&copy.id);
        }
    }
}

impl BackupStore for DriveStore {
    fn destination(&self) -> Destination {
        Destination::Drive
    }

    fn lock(&self) -> Result<Box<dyn StoreLock>, StoreError> {
        if self.held.swap(true, Ordering::SeqCst) {
            return Err(StoreError::Busy);
        }
        {
            let mut cache = self.cache();
            cache.known.clear();
            cache.written.clear();
        }
        let acquired = self.folder().and_then(|folder| lease::acquire(&self.api, &folder));
        let lease = match acquired {
            Ok(lease) => lease,
            Err(error) => {
                self.held.store(false, Ordering::SeqCst);
                return Err(error);
            }
        };
        let id = lease.id.clone();
        self.cache().lease = Some(lease);
        let store = self.clone();
        let release = move || {
            store.cache().lease = None;
            store.api.delete_once(&id);
            store.held.store(false, Ordering::SeqCst);
        };
        Ok(Box::new(Held {
            release: Some(Box::new(release)),
        }))
    }

    fn list(&self) -> Result<Vec<Object>, StoreError> {
        let found = self.api.search(APP_QUERY, None)?;
        let mut objects: BTreeSet<Object> = found.iter().filter_map(|remote| object(&remote.key)).collect();
        objects.extend(self.cache().written.iter().copied());
        Ok(objects.into_iter().collect())
    }

    fn size(&self, object: Object) -> Result<Option<u64>, StoreError> {
        match self.lookup(object)? {
            None => Ok(None),
            Some(remote) => remote.size.map(Some).ok_or(StoreError::Transient),
        }
    }

    fn info(&self, object: Object) -> Result<Option<ObjectInfo>, StoreError> {
        match self.lookup(object)? {
            None => Ok(None),
            Some(remote) => self.verified(remote),
        }
    }

    fn put(&self, object: Object, payload: &dyn Payload) -> Result<(), StoreError> {
        self.keep_lease()?;
        let expected = ObjectInfo {
            size: payload.size(),
            sha256: digest(payload).map_err(|error| StoreError::Failed(error.0))?,
        };
        let copies = self.copies(object)?;
        let intact = copies
            .iter()
            .find(|copy| copy.size == Some(expected.size) && copy.sha256 == Some(expected.sha256));
        if let Some(intact) = intact {
            self.discard_others(&copies, &intact.id);
            self.remember(object, intact.clone());
            return Ok(());
        }
        let remote = self.upload(object, payload, expected.sha256)?;
        if remote.trashed {
            self.cache().folder = None;
            let _ = self.api.delete(&remote.id);
            return Err(StoreError::Transient);
        }
        if self.verified(remote.clone())? != Some(expected) {
            let _ = self.api.delete(&remote.id);
            return Err(StoreError::Mismatch);
        }
        self.discard_others(&copies, &remote.id);
        self.remember(object, remote);
        Ok(())
    }

    fn read(&self, object: Object, offset: u64, buffer: &mut [u8]) -> Result<usize, StoreError> {
        for _ in 0..2 {
            let known = self.cache().known.get(&object).map(|remote| remote.id.clone());
            let id = match known {
                Some(id) => id,
                None => self.lookup(object)?.ok_or(StoreError::Missing)?.id,
            };
            match self.api.download(&id, offset, buffer, None)? {
                Some(count) => return Ok(count),
                None => self.forget(object),
            }
        }
        Err(StoreError::Missing)
    }

    fn remove(&self, object: Object) -> Result<(), StoreError> {
        self.keep_lease()?;
        let mut ids: BTreeSet<String> = self.copies(object)?.into_iter().map(|copy| copy.id).collect();
        ids.extend(self.cache().known.get(&object).map(|remote| remote.id.clone()));
        for id in ids {
            self.api.delete(&id)?;
        }
        self.forget(object);
        self.cache().sessions.retain(|(stored, _), _| *stored != object);
        Ok(())
    }
}
