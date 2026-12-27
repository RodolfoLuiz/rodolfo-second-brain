use std::collections::BTreeSet;
use std::path::Path;

use backup::{CheckError, DatabaseCheck, Inspected};
use rusqlite::{Connection, ErrorCode, OpenFlags};
use rusqlite_migration::Migrations;

use crate::database::{MIGRATIONS, user_version};
use crate::index_tables::{create_text_table, create_vector_table};
use crate::snapshot::{cited, sound};
use crate::sync_repository::hold_unfinished;
use crate::{Database, SCHEMA_VERSION, extension};

#[derive(Debug, Clone, Copy, Default)]
pub struct SqliteDatabaseCheck;

impl DatabaseCheck for SqliteDatabaseCheck {
    fn supported(&self) -> u32 {
        SCHEMA_VERSION
    }

    fn inspect(&self, database: &Path) -> Result<Inspected, CheckError> {
        extension::register();
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = Connection::open_with_flags(database, flags).map_err(failed)?;
        connection
            .pragma_update(None, "trusted_schema", false)
            .map_err(failed)?;
        let found = user_version(&connection).map_err(failed)?;
        if found > i64::from(SCHEMA_VERSION) {
            return Err(CheckError::NewerVersion {
                found,
                supported: SCHEMA_VERSION,
            });
        }
        let schema_version = u32::try_from(found).map_err(|_| CheckError::Integrity)?;
        if schema_version == 0 || !sound(&connection).map_err(failed)? {
            return Err(CheckError::Integrity);
        }
        if objects(&connection).map_err(failed)? != expected(schema_version, &connection)? {
            return Err(CheckError::Integrity);
        }
        let blobs = cited(&connection).map_err(failed)?.ok_or(CheckError::Integrity)?;
        Ok(Inspected {
            schema_version,
            blobs: blobs.into_iter().collect(),
        })
    }

    fn prepare(&self, database: &Path) -> Result<(), CheckError> {
        let opened = Database::open(database).map_err(|error| CheckError::Failed(error.to_string()))?;
        let connection = opened.connection();
        connection.execute("DELETE FROM backup_run", []).map_err(failed)?;
        hold_unfinished(&connection).map_err(failed)?;
        Ok(())
    }
}

fn objects(connection: &Connection) -> rusqlite::Result<BTreeSet<(String, String)>> {
    let mut statement = connection.prepare("SELECT type, name FROM sqlite_schema")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect()
}

fn expected(version: u32, file: &Connection) -> Result<BTreeSet<(String, String)>, CheckError> {
    let mut reference = Connection::open_in_memory().map_err(failed)?;
    let version = usize::try_from(version).map_err(|_| CheckError::Integrity)?;
    Migrations::from_slice(MIGRATIONS)
        .to_version(&mut reference, version)
        .map_err(|error| CheckError::Failed(error.to_string()))?;
    create_index_tables(file, &reference).map_err(failed)?;
    objects(&reference).map_err(failed)
}

fn create_index_tables(file: &Connection, reference: &Connection) -> rusqlite::Result<()> {
    if file.table_exists(None, "chunk_space")? {
        let mut statement = file.prepare("SELECT n FROM chunk_space")?;
        for number in statement.query_map([], |row| row.get(0))? {
            create_text_table(reference, number?)?;
        }
    }
    if file.table_exists(None, "embedding_model")? {
        let mut statement = file.prepare("SELECT n, dimensions FROM embedding_model")?;
        for model in statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))? {
            let (number, dimensions) = model?;
            create_vector_table(reference, number, dimensions)?;
        }
    }
    Ok(())
}

fn failed(error: rusqlite::Error) -> CheckError {
    match error.sqlite_error_code() {
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => CheckError::Integrity,
        _ => CheckError::Failed(error.to_string()),
    }
}
