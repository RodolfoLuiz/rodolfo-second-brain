use std::path::PathBuf;

use kernel::{NoteId, RepoId, Sha256, SpaceId};
use projects::{Category, Placement, ProjectRepository, ProjectRepositoryError, Recorded, RepoLink};
use rusqlite::{Error, Params, Row, ffi, params};

use crate::Database;
use crate::values::{instant, invalid, millis, parsed};

const PLACEMENT: &str = "note_id, space_id, category, done_at, content_sha256, recorded_at";
const REPO: &str = "id, space_id, folder, remote";

#[derive(Debug, Clone)]
pub struct SqliteProjects {
    database: Database,
}

impl SqliteProjects {
    pub(crate) fn new(database: Database) -> Self {
        Self { database }
    }

    fn select<T>(
        &self,
        sql: &str,
        params: impl Params,
        read: fn(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, ProjectRepositoryError> {
        let connection = self.database.connection();
        let mut statement = connection.prepare(sql).map_err(translate)?;
        let rows = statement.query_map(params, read).map_err(translate)?;
        rows.map(|row| row.map_err(translate)).collect()
    }
}

impl ProjectRepository for SqliteProjects {
    fn placement(&self, note: NoteId) -> Result<Option<Placement>, ProjectRepositoryError> {
        let sql = format!("SELECT {PLACEMENT} FROM project_note WHERE note_id = ?1");
        Ok(self.select(&sql, [note.to_string()], read_placement)?.pop())
    }

    fn placements(&self, space: SpaceId) -> Result<Vec<Placement>, ProjectRepositoryError> {
        let sql = format!("SELECT {PLACEMENT} FROM project_note WHERE space_id = ?1 ORDER BY note_id");
        self.select(&sql, [space.to_string()], read_placement)
    }

    fn save_placements(&self, placements: &[Placement]) -> Result<(), ProjectRepositoryError> {
        let mut connection = self.database.connection();
        let transaction = connection.transaction().map_err(translate)?;
        for placement in placements {
            let recorded = placement.recorded;
            transaction
                .execute(
                    "INSERT INTO project_note (note_id, space_id, category, done_at, content_sha256, recorded_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (note_id) DO UPDATE SET \
                     space_id = excluded.space_id, category = excluded.category, done_at = excluded.done_at, \
                     content_sha256 = excluded.content_sha256, recorded_at = excluded.recorded_at",
                    params![
                        placement.note.to_string(),
                        placement.space.to_string(),
                        category_text(placement.category),
                        placement.done_at.map(millis),
                        recorded.map(|recorded| recorded.fingerprint.to_string()),
                        recorded.map(|recorded| millis(recorded.at)),
                    ],
                )
                .map_err(translate)?;
        }
        transaction.commit().map_err(translate)
    }

    fn insert_repo(&self, link: &RepoLink) -> Result<(), ProjectRepositoryError> {
        let folder = match &link.folder {
            Some(folder) => Some(folder.to_str().ok_or_else(|| {
                ProjectRepositoryError::Storage("o caminho da pasta não é um texto Unicode".to_owned())
            })?),
            None => None,
        };
        let connection = self.database.connection();
        connection
            .execute(
                "INSERT INTO project_repo (id, space_id, folder, remote) VALUES (?1, ?2, ?3, ?4)",
                params![link.id.to_string(), link.space.to_string(), folder, link.remote],
            )
            .map_err(translate)?;
        Ok(())
    }

    fn repo(&self, id: RepoId) -> Result<Option<RepoLink>, ProjectRepositoryError> {
        let sql = format!("SELECT {REPO} FROM project_repo WHERE id = ?1");
        Ok(self.select(&sql, [id.to_string()], read_repo)?.pop())
    }

    fn repos(&self, space: SpaceId) -> Result<Vec<RepoLink>, ProjectRepositoryError> {
        let sql = format!("SELECT {REPO} FROM project_repo WHERE space_id = ?1 ORDER BY id");
        self.select(&sql, [space.to_string()], read_repo)
    }

    fn all_repos(&self) -> Result<Vec<RepoLink>, ProjectRepositoryError> {
        self.select(&format!("SELECT {REPO} FROM project_repo ORDER BY id"), [], read_repo)
    }

    fn delete_repo(&self, id: RepoId) -> Result<(), ProjectRepositoryError> {
        let connection = self.database.connection();
        let removed = connection
            .execute("DELETE FROM project_repo WHERE id = ?1", [id.to_string()])
            .map_err(translate)?;
        if removed == 0 {
            return Err(ProjectRepositoryError::NotFound);
        }
        Ok(())
    }
}

fn category_text(category: Category) -> &'static str {
    match category {
        Category::Todo => "todo",
        Category::Done => "done",
        Category::Architecture => "architecture",
        Category::Pending => "pending",
        Category::General => "general",
    }
}

fn read_placement(row: &Row<'_>) -> rusqlite::Result<Placement> {
    let text: String = row.get(2)?;
    let category = Category::ALL
        .into_iter()
        .find(|category| category_text(*category) == text)
        .ok_or_else(|| invalid(2))?;
    let recorded = match row.get::<_, Option<String>>(4)? {
        Some(_) => Some(Recorded {
            fingerprint: parsed::<Sha256>(row, 4)?,
            at: instant(row, 5)?,
        }),
        None => None,
    };
    Ok(Placement {
        note: parsed(row, 0)?,
        space: parsed(row, 1)?,
        category,
        done_at: row.get::<_, Option<i64>>(3)?.map(|_| instant(row, 3)).transpose()?,
        recorded,
    })
}

fn read_repo(row: &Row<'_>) -> rusqlite::Result<RepoLink> {
    Ok(RepoLink {
        id: parsed(row, 0)?,
        space: parsed(row, 1)?,
        folder: row.get::<_, Option<String>>(2)?.map(PathBuf::from),
        remote: row.get(3)?,
    })
}

fn translate(error: Error) -> ProjectRepositoryError {
    match error.sqlite_error().map(|failure| failure.extended_code) {
        Some(ffi::SQLITE_CONSTRAINT_PRIMARYKEY) => ProjectRepositoryError::DuplicateId,
        _ => ProjectRepositoryError::Storage(error.to_string()),
    }
}
