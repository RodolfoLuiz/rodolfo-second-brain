use cards::{Origins, OriginsError};
use kernel::{SourceRef, SpaceId};

use crate::Database;

#[derive(Debug, Clone)]
pub struct SqliteOrigins {
    database: Database,
}

impl SqliteOrigins {
    pub(crate) fn new(database: Database) -> Self {
        Self { database }
    }
}

impl Origins for SqliteOrigins {
    fn holds(&self, space: SpaceId, source: &SourceRef) -> Result<bool, OriginsError> {
        let (sql, key) = match source {
            SourceRef::Note { note } => (
                "SELECT 1 FROM note WHERE space_id = ?1 AND id = ?2 AND deleted_at IS NULL",
                note.to_string(),
            ),
            SourceRef::EpubExcerpt { book, .. } => (
                "SELECT 1 FROM study_book WHERE space_id = ?1 AND book_sha256 = ?2",
                book.to_string(),
            ),
            SourceRef::Class { .. } | SourceRef::Repository { .. } => return Ok(false),
        };
        let connection = self.database.connection();
        let found = connection
            .prepare(sql)
            .and_then(|mut statement| statement.exists([space.to_string(), key]));
        found.map_err(|error| OriginsError(error.to_string()))
    }
}
