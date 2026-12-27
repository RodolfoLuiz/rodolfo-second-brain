use backup::{BackupId, BackupLog, Destination, Failure, LogError, Run, RunState};
use rusqlite::{Row, params};
use time::OffsetDateTime;

use crate::Database;
use crate::values::{instant, invalid, millis, parsed};

#[derive(Debug, Clone)]
pub struct SqliteBackupLog {
    database: Database,
}

impl SqliteBackupLog {
    pub(crate) fn new(database: Database) -> Self {
        Self { database }
    }

    fn execute(&self, sql: &str, params: impl rusqlite::Params) -> Result<usize, LogError> {
        self.database.connection().execute(sql, params).map_err(failed)
    }

    fn finish(&self, id: BackupId, state: &str, failure: Option<Failure>, at: OffsetDateTime) -> Result<(), LogError> {
        let changed = self.execute(
            "UPDATE backup_run SET state = ?2, failure = ?3, finished_at = ?4 WHERE id = ?1 AND state = 'running'",
            params![id.to_string(), state, failure.map(failure_text), millis(at)],
        )?;
        (changed == 1)
            .then_some(())
            .ok_or_else(|| LogError("execução desconhecida ou já encerrada".to_owned()))
    }
}

impl BackupLog for SqliteBackupLog {
    fn begin(&self, id: BackupId, destination: Destination, at: OffsetDateTime) -> Result<(), LogError> {
        self.execute(
            "INSERT INTO backup_run (id, destination, state, started_at) VALUES (?1, ?2, 'running', ?3)",
            params![id.to_string(), destination_text(destination), millis(at)],
        )?;
        Ok(())
    }

    fn complete(&self, id: BackupId, at: OffsetDateTime) -> Result<(), LogError> {
        self.finish(id, "completed", None, at)
    }

    fn fail(&self, id: BackupId, failure: Failure, at: OffsetDateTime) -> Result<(), LogError> {
        self.finish(id, "failed", Some(failure), at)
    }

    fn interrupt_running(&self, destination: Destination, at: OffsetDateTime) -> Result<(), LogError> {
        self.execute(
            "UPDATE backup_run SET state = 'failed', failure = 'interrupted', finished_at = ?2
             WHERE destination = ?1 AND state = 'running'",
            params![destination_text(destination), millis(at)],
        )?;
        Ok(())
    }

    fn last_completed(&self, destination: Destination) -> Result<Option<OffsetDateTime>, LogError> {
        let connection = self.database.connection();
        let mut statement = connection
            .prepare(
                "SELECT finished_at FROM backup_run WHERE destination = ?1 AND state = 'completed'
                 ORDER BY finished_at DESC LIMIT 1",
            )
            .map_err(failed)?;
        let mut rows = statement
            .query_map([destination_text(destination)], |row| instant(row, 0))
            .map_err(failed)?;
        rows.next().transpose().map_err(failed)
    }

    fn runs(&self) -> Result<Vec<Run>, LogError> {
        let connection = self.database.connection();
        let mut statement = connection
            .prepare(
                "SELECT id, destination, state, failure, started_at, finished_at FROM backup_run
                 ORDER BY started_at, id",
            )
            .map_err(failed)?;
        let rows = statement.query_map([], read).map_err(failed)?;
        rows.collect::<rusqlite::Result<_>>().map_err(failed)
    }
}

fn failed(error: rusqlite::Error) -> LogError {
    LogError(error.to_string())
}

fn destination_text(destination: Destination) -> &'static str {
    match destination {
        Destination::Folder => "folder",
        Destination::Drive => "drive",
    }
}

const FAILURES: [(Failure, &str); 7] = [
    (Failure::Interrupted, "interrupted"),
    (Failure::Cancelled, "cancelled"),
    (Failure::Snapshot, "snapshot"),
    (Failure::Blobs, "blobs"),
    (Failure::Destination, "destination"),
    (Failure::Full, "full"),
    (Failure::Verification, "verification"),
];

fn failure_text(failure: Failure) -> &'static str {
    let found = FAILURES.iter().find(|(one, _)| *one == failure);
    found.map_or("destination", |(_, text)| text)
}

fn read(row: &Row<'_>) -> rusqlite::Result<Run> {
    let destination = match row.get::<_, String>(1)?.as_str() {
        "folder" => Destination::Folder,
        "drive" => Destination::Drive,
        _ => return Err(invalid(1)),
    };
    let state = match row.get::<_, String>(2)?.as_str() {
        "running" => RunState::Running,
        "completed" => RunState::Completed,
        _ => {
            let failure: String = row.get(3)?;
            let found = FAILURES.iter().find(|(_, text)| *text == failure);
            RunState::Failed(found.ok_or_else(|| invalid(3))?.0)
        }
    };
    let finished: Option<i64> = row.get(5)?;
    Ok(Run {
        id: parsed(row, 0)?,
        destination,
        state,
        started_at: instant(row, 4)?,
        finished_at: finished.map(|_| instant(row, 5)).transpose()?,
    })
}
