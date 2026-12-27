use kernel::{SettingError, SettingStore};
use rusqlite::OptionalExtension;

use crate::Database;

#[derive(Debug, Clone)]
pub struct SqliteSettings {
    database: Database,
}

impl SqliteSettings {
    pub fn new(database: Database) -> Self {
        Self { database }
    }
}

impl SettingStore for SqliteSettings {
    fn get(&self, key: &str) -> Result<Option<String>, SettingError> {
        self.database
            .connection()
            .query_row("SELECT value FROM setting WHERE key = ?1", [key], |row| row.get(0))
            .optional()
            .map_err(failed)
    }

    fn set(&self, key: &str, value: &str) -> Result<(), SettingError> {
        self.database
            .connection()
            .execute(
                "INSERT INTO setting (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [key, value],
            )
            .map(drop)
            .map_err(failed)
    }
}

fn failed(error: rusqlite::Error) -> SettingError {
    SettingError(error.to_string())
}
