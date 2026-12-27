use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;

use kernel::{IdGenerator, Sha256};

use crate::catalog::read_manifest;
use crate::{
    BackupId, BackupStore, FileEntry, Manifest, ManifestError, Object, Payload, ReadFailed, StoreError, digest,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Database,
    Blob(Sha256),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AreaError {
    #[error(
        "os dados estão abertos por outro programa (por exemplo o rodolfo-second-brain-mcp usado pelo Claude Code) \
         ou sem permissão de troca; feche-o e tente de novo. Nada foi alterado"
    )]
    InUse,
    #[error("sem espaço em disco para restaurar; nada foi alterado")]
    Full,
    #[error("a troca dos dados foi interrompida; ela será resolvida na próxima abertura")]
    Interrupted,
    #[error("os diretórios de dados estão em um estado inesperado; nada foi apagado")]
    Unexpected,
    #[error("falha ao manipular os dados locais: {0}")]
    Failed(String),
}

pub trait Staging: Send {
    // Writes durably and returns what ended up on disk.
    fn write(&self, item: Item, source: &dyn Payload) -> Result<Box<dyn Payload>, AreaError>;
    fn database(&self) -> &Path;
    fn commit(self: Box<Self>) -> Result<Option<BackupId>, AreaError>;
}

pub trait RestoreArea: Send + Sync {
    fn begin(&self, id: BackupId) -> Result<Box<dyn Staging>, AreaError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CheckError {
    #[error("o banco do backup está corrompido")]
    Integrity,
    #[error("o backup é de uma versão mais nova do app (formato {found}; este entende até o {supported})")]
    NewerVersion { found: i64, supported: u32 },
    #[error("não foi possível preparar o banco do backup: {0}")]
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inspected {
    pub schema_version: u32,
    pub blobs: BTreeSet<Sha256>,
}

pub trait DatabaseCheck: Send + Sync {
    fn supported(&self) -> u32;
    fn inspect(&self, database: &Path) -> Result<Inspected, CheckError>;
    fn prepare(&self, database: &Path) -> Result<(), CheckError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RestoreError {
    #[error("backup não encontrado ou incompleto")]
    NotComplete,
    #[error("{0}")]
    Manifest(#[from] ManifestError),
    #[error("o backup não passou na verificação: {0}; os dados atuais não mudaram")]
    Corrupt(&'static str),
    #[error("{0}")]
    Check(#[from] CheckError),
    #[error("{0}")]
    Store(#[from] StoreError),
    #[error("{0}")]
    Area(#[from] AreaError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Restored {
    pub previous: Option<BackupId>,
}

pub struct Prepared {
    staging: Box<dyn Staging>,
    pub manifest: Manifest,
}

impl Prepared {
    // The verified copy, still apart from the data in use.
    pub fn database(&self) -> &Path {
        self.staging.database()
    }

    // The caller must have closed the database before this.
    pub fn apply(self) -> Result<Restored, RestoreError> {
        Ok(Restored {
            previous: self.staging.commit()?,
        })
    }
}

struct Remote<'a> {
    store: &'a dyn BackupStore,
    object: Object,
    size: u64,
    failure: RefCell<Option<StoreError>>,
}

impl Payload for Remote<'_> {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ReadFailed> {
        self.store.read(self.object, offset, buffer).map_err(|error| {
            let message = error.to_string();
            self.failure.replace(Some(error));
            ReadFailed(message)
        })
    }
}

#[derive(Clone, Copy)]
pub struct Restorer<'a> {
    pub store: &'a dyn BackupStore,
    pub area: &'a dyn RestoreArea,
    pub database: &'a dyn DatabaseCheck,
    pub ids: &'a dyn IdGenerator,
}

impl Restorer<'_> {
    pub fn prepare(&self, id: BackupId) -> Result<Prepared, RestoreError> {
        let manifest = read_manifest(self.store, Object::Manifest(id))?.ok_or(RestoreError::NotComplete)??;
        let supported = self.database.supported();
        if manifest.schema_version > supported {
            let found = i64::from(manifest.schema_version);
            return Err(CheckError::NewerVersion { found, supported }.into());
        }
        let files: Vec<(Item, Object, FileEntry)> =
            std::iter::once((Item::Database, Object::Database(id), manifest.database))
                .chain(
                    manifest
                        .blobs
                        .iter()
                        .map(|blob| (Item::Blob(blob.sha256), Object::Blob(blob.sha256), *blob)),
                )
                .collect();
        for (item, object, file) in &files {
            match self.store.size(*object)? {
                Some(size) if size == file.size => {}
                None if *item == Item::Database => return Err(RestoreError::NotComplete),
                None => return Err(RestoreError::Corrupt("falta um arquivo de livro ou imagem")),
                Some(_) => return Err(RestoreError::Corrupt("o tamanho de um arquivo difere do manifesto")),
            }
        }

        let staging = self.area.begin(BackupId::from(self.ids.next_id()))?;
        for (item, object, file) in files {
            self.receive(&*staging, item, object, file)?;
        }
        let inspected = self.database.inspect(staging.database())?;
        if inspected.schema_version != manifest.schema_version {
            return Err(RestoreError::Corrupt("a versão do banco difere do manifesto"));
        }
        if inspected.blobs != manifest.blobs.iter().map(|blob| blob.sha256).collect() {
            return Err(RestoreError::Corrupt(
                "os arquivos citados pelo banco diferem do manifesto",
            ));
        }
        self.database.prepare(staging.database())?;
        Ok(Prepared { staging, manifest })
    }

    fn receive(&self, staging: &dyn Staging, item: Item, object: Object, file: FileEntry) -> Result<(), RestoreError> {
        let remote = Remote {
            store: self.store,
            object,
            size: file.size,
            failure: RefCell::new(None),
        };
        let written = match staging.write(item, &remote) {
            Ok(written) => written,
            Err(error) => return Err(remote.failure.into_inner().map_or(error.into(), RestoreError::Store)),
        };
        let sha256 = digest(&*written).map_err(|error| AreaError::Failed(error.0))?;
        (written.size() == file.size && sha256 == file.sha256)
            .then_some(())
            .ok_or(RestoreError::Corrupt("o conteúdo de um arquivo difere do manifesto"))
    }
}
