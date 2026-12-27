use kernel::SpaceId;
use rusqlite::{Error, Row, ffi, params};
use spaces::{Space, SpaceKind, SpaceLink, SpaceName, SpaceRepository, SpaceRepositoryError};

use crate::Database;

const COLUMNS: &str = "space.id, space.kind, space.name, space.archived";

#[derive(Debug, Clone)]
pub struct SqliteSpaces {
    database: Database,
}

impl SqliteSpaces {
    pub(crate) fn new(database: Database) -> Self {
        Self { database }
    }

    fn execute(&self, sql: &str, params: impl rusqlite::Params) -> Result<usize, SpaceRepositoryError> {
        self.database.connection().execute(sql, params).map_err(translate)
    }

    fn select(&self, sql: &str, params: impl rusqlite::Params) -> Result<Vec<Space>, SpaceRepositoryError> {
        let connection = self.database.connection();
        let mut statement = connection.prepare(sql).map_err(translate)?;
        let rows = statement.query_map(params, read).map_err(translate)?;
        rows.map(|row| row.map_err(translate)?).collect()
    }
}

impl SpaceRepository for SqliteSpaces {
    fn insert(&self, space: &Space) -> Result<(), SpaceRepositoryError> {
        self.execute(
            "INSERT INTO space (id, kind, name, name_key, archived) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                space.id.to_string(),
                kind_text(space.kind),
                space.name.as_str(),
                space.name.key(),
                space.archived
            ],
        )?;
        Ok(())
    }

    fn update(&self, space: &Space) -> Result<(), SpaceRepositoryError> {
        let changed = self.execute(
            "UPDATE space SET kind = ?2, name = ?3, name_key = ?4, archived = ?5 WHERE id = ?1",
            params![
                space.id.to_string(),
                kind_text(space.kind),
                space.name.as_str(),
                space.name.key(),
                space.archived
            ],
        )?;
        if changed == 0 {
            return Err(SpaceRepositoryError::NotFound);
        }
        Ok(())
    }

    fn find(&self, id: SpaceId) -> Result<Option<Space>, SpaceRepositoryError> {
        let sql = format!("SELECT {COLUMNS} FROM space WHERE id = ?1");
        Ok(self.select(&sql, [id.to_string()])?.pop())
    }

    fn list(&self) -> Result<Vec<Space>, SpaceRepositoryError> {
        self.select(&format!("SELECT {COLUMNS} FROM space ORDER BY id"), [])
    }

    fn add_link(&self, link: SpaceLink) -> Result<(), SpaceRepositoryError> {
        let (low, high) = link.ends();
        self.execute(
            "INSERT INTO space_link (low_id, high_id) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
            [low.to_string(), high.to_string()],
        )?;
        Ok(())
    }

    fn remove_link(&self, link: SpaceLink) -> Result<(), SpaceRepositoryError> {
        let (low, high) = link.ends();
        self.execute(
            "DELETE FROM space_link WHERE low_id = ?1 AND high_id = ?2",
            [low.to_string(), high.to_string()],
        )?;
        Ok(())
    }

    fn linked(&self, id: SpaceId) -> Result<Vec<Space>, SpaceRepositoryError> {
        let sql = format!(
            "SELECT {COLUMNS} FROM space_link JOIN space \
             ON space.id = iif(space_link.low_id = ?1, space_link.high_id, space_link.low_id) \
             WHERE space_link.low_id = ?1 OR space_link.high_id = ?1 ORDER BY space.id"
        );
        self.select(&sql, [id.to_string()])
    }
}

fn kind_text(kind: SpaceKind) -> &'static str {
    match kind {
        SpaceKind::Study => "study",
        SpaceKind::Project => "project",
    }
}

fn read(row: &Row<'_>) -> rusqlite::Result<Result<Space, SpaceRepositoryError>> {
    let id: String = row.get(0)?;
    let kind: String = row.get(1)?;
    let name: String = row.get(2)?;
    let archived = row.get(3)?;
    Ok(decode(&id, &kind, &name, archived))
}

fn decode(id: &str, kind: &str, name: &str, archived: bool) -> Result<Space, SpaceRepositoryError> {
    let corrupt = || SpaceRepositoryError::Storage(format!("registro de espaço inválido: {id}"));
    let kind = match kind {
        "study" => SpaceKind::Study,
        "project" => SpaceKind::Project,
        _ => return Err(corrupt()),
    };
    Ok(Space {
        id: id.parse().map_err(|_| corrupt())?,
        kind,
        name: SpaceName::new(name).map_err(|_| corrupt())?,
        archived,
    })
}

fn translate(error: Error) -> SpaceRepositoryError {
    match error.sqlite_error().map(|failure| failure.extended_code) {
        Some(ffi::SQLITE_CONSTRAINT_UNIQUE) => SpaceRepositoryError::NameTaken,
        Some(ffi::SQLITE_CONSTRAINT_PRIMARYKEY) => SpaceRepositoryError::DuplicateId,
        Some(ffi::SQLITE_CONSTRAINT_FOREIGNKEY) => SpaceRepositoryError::NotFound,
        _ => SpaceRepositoryError::Storage(error.to_string()),
    }
}
