use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rusqlite::{Connection, MAIN_DB, OpenFlags};
use rusqlite_migration::{M, Migrations};

use crate::{
    SqliteBackupLog, SqliteBooks, SqliteBrain, SqliteCards, SqliteClasses, SqliteDrafts, SqliteEvaluation,
    SqliteModels, SqliteNotes, SqliteOrigins, SqliteProjects, SqliteSpaces, SqliteSync, extension,
};

#[cfg(test)]
mod tests;

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const MIGRATIONS: &[M<'static>] = &[
    M::up(include_str!("../migrations/001_foundation.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/002_reading.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/003_cards.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/004_backup.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/005_sync.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/006_brain.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/007_card_images.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/008_projects.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/009_classes.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/010_memory_models.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/011_class_reading.sql")).foreign_key_check(),
];
pub const SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("o banco de dados ainda não existe em {}; abra o app primeiro", .0.display())]
    Missing(PathBuf),
    #[error(
        "os dados foram criados por uma versão mais nova do app (formato {found}; este programa entende até o \
         {supported}); atualize o programa. Nada foi alterado"
    )]
    NewerVersion { found: i64, supported: i64 },
    #[error(
        "os dados estão no formato {found} e este programa exige o {supported}; abra o app para atualizá-los. \
         Nada foi alterado"
    )]
    OlderVersion { found: i64, supported: i64 },
    #[error("não foi possível copiar os dados antes de atualizá-los; nada foi alterado: {0}")]
    Backup(String),
    #[error(
        "a atualização dos dados falhou e os dados anteriores continuam intactos{}: {cause}",
        .backup.as_ref().map(|path| format!("; há uma cópia em {}", path.display())).unwrap_or_default()
    )]
    Migration { backup: Option<PathBuf>, cause: String },
    #[error("o banco de dados não aceitou o modo WAL (ficou em {0})")]
    Journal(String),
    #[error("falha no arquivo do banco de dados: {0}")]
    Io(#[from] std::io::Error),
    #[error("falha no banco de dados: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

fn lock(path: &Path) -> std::io::Result<File> {
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    let file = File::options().create(true).truncate(false).write(true).open(name)?;
    file.lock()?;
    Ok(file)
}

fn shared(path: &Path) -> std::io::Result<File> {
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    let file = File::options().create(true).truncate(false).write(true).open(name)?;
    file.lock_shared()?;
    Ok(file)
}

fn latest(migrations: &[M<'_>]) -> i64 {
    i64::try_from(migrations.len()).unwrap_or(i64::MAX)
}

pub(crate) fn user_version(connection: &Connection) -> rusqlite::Result<i64> {
    connection.query_row("PRAGMA user_version", [], |row| row.get(0))
}

fn probe(path: &Path) -> rusqlite::Result<i64> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(path, flags)?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    user_version(&connection)
}

fn configure(connection: &Connection) -> Result<(), OpenError> {
    connection.busy_timeout(BUSY_TIMEOUT)?;
    connection.pragma_update(None, "foreign_keys", true)?;
    let journal: String = connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    if journal != "wal" {
        return Err(OpenError::Journal(journal));
    }
    Ok(())
}

fn migrate(connection: &mut Connection, path: &Path, migrations: &[M<'_>], found: i64) -> Result<(), OpenError> {
    let has_data: bool = connection.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_schema)", [], |row| row.get(0))?;
    let backup = if has_data {
        Some(back_up(connection, path, found).map_err(OpenError::Backup)?)
    } else {
        None
    };
    // Rebuilding a referenced table with foreign keys on would cascade into its children.
    connection.pragma_update(None, "foreign_keys", false)?;
    if let Err(error) = Migrations::from_slice(migrations).to_latest(connection) {
        return Err(OpenError::Migration {
            backup,
            cause: error.to_string(),
        });
    }
    connection.pragma_update(None, "foreign_keys", true)?;
    Ok(())
}

fn back_up(connection: &Connection, path: &Path, version: i64) -> Result<PathBuf, String> {
    let directory = path.with_file_name("backups");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut sequence = 1_u32;
    let target = loop {
        let candidate = directory.join(format!("{name}.v{version}.{sequence}.bak"));
        if !candidate.exists() {
            break candidate;
        }
        sequence += 1;
    };
    let partial = target.with_extension("partial");
    let _ = fs::remove_file(&partial);
    connection
        .backup(MAIN_DB, &partial, None::<fn(rusqlite::backup::Progress)>)
        .map_err(|error| error.to_string())?;
    fs::rename(&partial, &target).map_err(|error| error.to_string())?;
    Ok(target)
}

#[derive(Debug, Clone)]
pub struct Database {
    connection: Arc<Mutex<Connection>>,
    // Declared after the connection: released only once the database is closed.
    _in_use: Option<Arc<File>>,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self, OpenError> {
        Self::migrating(path, MIGRATIONS)
    }

    pub fn open_current(path: &Path) -> Result<Self, OpenError> {
        Self::current(path, MIGRATIONS)
    }

    // Blocks migrations while it lives: for short uses outside the app.
    pub fn open_held(path: &Path) -> Result<Self, OpenError> {
        Self::held(path, MIGRATIONS)
    }

    fn migrating(path: &Path, migrations: &[M<'_>]) -> Result<Self, OpenError> {
        extension::register();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let _lock = lock(path)?;
        let supported = latest(migrations);
        // The probe must precede any read-write connection, which could alter a newer database.
        if fs::metadata(path).is_ok_and(|file| file.len() > 0) {
            let found = probe(path)?;
            if !(0..=supported).contains(&found) {
                return Err(OpenError::NewerVersion { found, supported });
            }
        }
        let mut connection = Connection::open(path)?;
        configure(&connection)?;
        let found = user_version(&connection)?;
        if found < supported {
            migrate(&mut connection, path, migrations, found)?;
        }
        Ok(Self::wrap(connection))
    }

    fn current(path: &Path, migrations: &[M<'_>]) -> Result<Self, OpenError> {
        if !path.try_exists()? {
            return Err(OpenError::Missing(path.to_owned()));
        }
        let _lock = lock(path)?;
        Self::unmigrated(path, latest(migrations))
    }

    fn held(path: &Path, migrations: &[M<'_>]) -> Result<Self, OpenError> {
        if !path.try_exists()? {
            return Err(OpenError::Missing(path.to_owned()));
        }
        let in_use = shared(path)?;
        let mut database = Self::unmigrated(path, latest(migrations))?;
        database._in_use = Some(Arc::new(in_use));
        Ok(database)
    }

    fn unmigrated(path: &Path, supported: i64) -> Result<Self, OpenError> {
        extension::register();
        let found = probe(path)?;
        if (0..supported).contains(&found) {
            return Err(OpenError::OlderVersion { found, supported });
        }
        if found != supported {
            return Err(OpenError::NewerVersion { found, supported });
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = Connection::open_with_flags(path, flags)?;
        configure(&connection)?;
        Ok(Self::wrap(connection))
    }

    // Swaps the file for an empty memory database in every clone, so the data folder can be moved.
    pub fn close(&self) -> Result<(), OpenError> {
        let idle = Connection::open_in_memory()?;
        let open = std::mem::replace(&mut *self.connection(), idle);
        open.close().map_err(|(_, error)| error.into())
    }

    pub fn reopen(&self, path: &Path) -> Result<(), OpenError> {
        // Migrating takes a lock that another program holding the current database would never release.
        let fresh = match Self::unmigrated(path, latest(MIGRATIONS)) {
            Err(OpenError::OlderVersion { .. }) => Self::open(path),
            opened => opened,
        }?;
        let fresh = Arc::try_unwrap(fresh.connection).map_err(|_| OpenError::Missing(path.to_owned()))?;
        *self.connection() = fresh.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(())
    }

    pub fn spaces(&self) -> SqliteSpaces {
        SqliteSpaces::new(self.clone())
    }

    pub fn backup_log(&self) -> SqliteBackupLog {
        SqliteBackupLog::new(self.clone())
    }

    pub fn brain(&self) -> SqliteBrain {
        SqliteBrain::new(self.clone())
    }

    pub fn evaluation(&self) -> SqliteEvaluation {
        SqliteEvaluation::new(self.clone())
    }

    pub fn books(&self) -> SqliteBooks {
        SqliteBooks::new(self.clone())
    }

    pub fn models(&self) -> SqliteModels {
        SqliteModels::new(self.clone())
    }

    pub fn cards(&self) -> SqliteCards {
        SqliteCards::new(self.clone())
    }

    pub fn classes(&self) -> SqliteClasses {
        SqliteClasses::new(self.clone())
    }

    pub fn projects(&self) -> SqliteProjects {
        SqliteProjects::new(self.clone())
    }

    pub fn notes(&self) -> SqliteNotes {
        SqliteNotes::new(self.clone())
    }

    pub fn drafts(&self) -> SqliteDrafts {
        SqliteDrafts::new(self.clone())
    }

    pub fn origins(&self) -> SqliteOrigins {
        SqliteOrigins::new(self.clone())
    }

    pub fn sync_queue(&self) -> SqliteSync {
        SqliteSync::new(self.clone())
    }

    fn wrap(connection: Connection) -> Self {
        Self {
            connection: Arc::new(Mutex::new(connection)),
            _in_use: None,
        }
    }

    pub(crate) fn connection(&self) -> MutexGuard<'_, Connection> {
        self.connection.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
