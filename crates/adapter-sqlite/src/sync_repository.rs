use std::time::Duration;

use cards::{CardDraft, DraftRepositoryError, Shelf};
use kernel::{JobId, SpaceId, SyncItemId, SyncRunId};
use rusqlite::{Connection, Error, OptionalExtension, Params, Row, Transaction, TransactionBehavior, ffi, params};
use sync::{
    Claim, ExcerptRef, Failure, JobState, MAX_ATTEMPTS, NewItem, QueueError, Release, Run, SyncRepository, Task,
};
use time::OffsetDateTime;

use crate::Database;
use crate::drafts_repository;
use crate::values::{instant, invalid, millis, parsed};

const TASK: &str = "job.id, item.id, item.source, item.content_sha256, job.state, job.failure, job.attempts, \
                    job.lease_until";
const TASKS: &str = "job JOIN sync_item AS item ON item.id = job.item_id AND job.kind = 'cards'";
// Only a running or finished task may keep proposed drafts; anything else is partial work.
const DISCARD_STAGED: &str = "DELETE FROM card_draft WHERE state = 'proposed' AND item_id IN \
                              (SELECT item_id FROM job WHERE state IN ('pending', 'cancelled'))";
const HOLD_UNFINISHED: &str = "UPDATE job SET state = 'pending', lease_until = NULL, \
                               failure = coalesce(failure, 'interrupted') WHERE state IN ('pending', 'running')";

type Outcome<T> = Result<T, QueueError>;

#[derive(Debug, Clone)]
pub struct SqliteSync {
    database: Database,
}

pub(crate) fn hold_unfinished(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute(HOLD_UNFINISHED, [])?;
    connection.execute(DISCARD_STAGED, [])?;
    Ok(())
}

impl SqliteSync {
    pub(crate) fn new(database: Database) -> Self {
        Self { database }
    }

    fn transaction<T>(&self, work: impl FnOnce(&Transaction<'_>) -> Outcome<T>) -> Outcome<T> {
        let mut connection = self.database.connection();
        // Taking the write lock up front keeps two processes from claiming the same task.
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(translate)?;
        let value = work(&transaction)?;
        transaction.commit().map_err(translate)?;
        Ok(value)
    }

    fn in_run<T>(
        &self,
        space: SpaceId,
        run: SyncRunId,
        work: impl FnOnce(&Transaction<'_>) -> Outcome<T>,
    ) -> Outcome<T> {
        self.transaction(|transaction| {
            started(transaction, space, run)?;
            work(transaction)
        })
    }
}

impl SyncRepository for SqliteSync {
    fn enqueue(&self, space: SpaceId, run: SyncRunId, items: &[NewItem], at: OffsetDateTime) -> Outcome<usize> {
        self.transaction(|transaction| {
            let mut queued: Vec<&NewItem> = Vec::new();
            for new in items {
                let key = [
                    space.to_string(),
                    new.excerpt.source.to_string(),
                    new.excerpt.hash.to_string(),
                ];
                let busy = exists(
                    transaction,
                    &format!(
                        "SELECT 1 FROM {TASKS} WHERE item.space_id = ?1 AND item.source = ?2 \
                         AND item.content_sha256 = ?3 AND job.state IN ('done', 'running')"
                    ),
                    key.clone(),
                )?;
                if busy || queued.iter().any(|known| known.excerpt == new.excerpt) {
                    continue;
                }
                let replaced = "SELECT item.id FROM sync_item AS item WHERE item.space_id = ?1 AND item.source = ?2 \
                                AND item.content_sha256 = ?3";
                run_sql(
                    transaction,
                    &format!(
                        "UPDATE job SET state = 'cancelled', failure = NULL WHERE state = 'pending' \
                         AND item_id IN ({replaced})"
                    ),
                    key,
                )?;
                queued.push(new);
            }
            run_sql(transaction, DISCARD_STAGED, [])?;
            if queued.is_empty() {
                return Ok(0);
            }
            run_sql(
                transaction,
                "INSERT INTO sync_run (id, space_id, created_at) VALUES (?1, ?2, ?3)",
                params![run.to_string(), space.to_string(), millis(at)],
            )?;
            for (position, new) in (0_i64..).zip(&queued) {
                run_sql(
                    transaction,
                    "INSERT INTO sync_item (id, run_id, space_id, position, source, content_sha256) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        new.item.to_string(),
                        run.to_string(),
                        space.to_string(),
                        position,
                        new.excerpt.source.to_string(),
                        new.excerpt.hash.to_string(),
                    ],
                )?;
                run_sql(
                    transaction,
                    "INSERT INTO job (id, space_id, run_id, item_id, kind, state, attempts, updated_at) \
                     VALUES (?1, ?2, ?3, ?4, 'cards', 'pending', 0, ?5)",
                    params![
                        new.job.to_string(),
                        space.to_string(),
                        run.to_string(),
                        new.item.to_string(),
                        millis(at),
                    ],
                )?;
            }
            Ok(queued.len())
        })
    }

    fn processed(&self, space: SpaceId, excerpt: &ExcerptRef) -> Outcome<bool> {
        exists(
            &self.database.connection(),
            &format!(
                "SELECT 1 FROM {TASKS} WHERE item.space_id = ?1 AND item.source = ?2 AND item.content_sha256 = ?3 \
                 AND job.state = 'done'"
            ),
            [space.to_string(), excerpt.source.to_string(), excerpt.hash.to_string()],
        )
    }

    fn done(&self, space: SpaceId) -> Outcome<Vec<ExcerptRef>> {
        let connection = self.database.connection();
        let sql = format!(
            "SELECT item.source, item.content_sha256 FROM {TASKS} WHERE item.space_id = ?1 AND job.state = 'done' \
             ORDER BY item.source, item.content_sha256"
        );
        let mut statement = connection.prepare(&sql).map_err(translate)?;
        let rows = statement.query_map([space.to_string()], |row| {
            Ok(ExcerptRef {
                source: parsed(row, 0)?,
                hash: parsed(row, 1)?,
            })
        });
        rows.map_err(translate)?
            .collect::<rusqlite::Result<_>>()
            .map_err(translate)
    }

    fn claim(&self, space: SpaceId, run: SyncRunId, now: OffsetDateTime, lease: Duration) -> Outcome<Option<Claim>> {
        self.transaction(|transaction| {
            let ids = params![space.to_string(), run.to_string(), millis(now), MAX_ATTEMPTS];
            run_sql(
                transaction,
                "UPDATE job SET state = 'pending', lease_until = NULL, failure = 'interrupted', updated_at = ?3 \
                 WHERE space_id = ?1 AND run_id = ?2 AND state = 'running' AND lease_until <= ?3 AND attempts >= ?4",
                ids,
            )?;
            let free = format!(
                "SELECT {TASK} FROM {TASKS} WHERE job.space_id = ?1 AND job.run_id = ?2 AND \
                 ((job.state = 'pending' AND job.failure IS NULL) OR (job.state = 'running' AND job.lease_until <= ?3)) \
                 ORDER BY item.position LIMIT 1"
            );
            let found = transaction
                .query_row(
                    &free,
                    params![space.to_string(), run.to_string(), millis(now)],
                    read_task,
                )
                .optional()
                .map_err(translate)?;
            let claim = found.map(|task| Claim {
                job: task.job,
                space,
                run,
                item: task.item,
                excerpt: task.excerpt,
                attempt: task.attempts.saturating_add(1),
            });
            if let Some(claim) = &claim {
                let until = millis(now).saturating_add(i64::try_from(lease.as_millis()).unwrap_or(i64::MAX));
                run_sql(
                    transaction,
                    "UPDATE job SET state = 'running', attempts = ?2, lease_until = ?3, updated_at = ?4 WHERE id = ?1",
                    params![claim.job.to_string(), claim.attempt, until, millis(now)],
                )?;
            }
            run_sql(
                transaction,
                "DELETE FROM card_draft WHERE state = 'proposed' AND item_id IN \
                 (SELECT item_id FROM job WHERE run_id = ?1 AND (state = 'pending' OR (state = 'running' \
                 AND attempts <> card_draft.attempt)))",
                [run.to_string()],
            )?;
            Ok(claim)
        })
    }

    fn complete(
        &self,
        claim: &Claim,
        at: OffsetDateTime,
        decide: &mut dyn FnMut(&Shelf) -> Vec<CardDraft>,
    ) -> Outcome<()> {
        self.transaction(|transaction| {
            owned(transaction, claim)?;
            let shelf = drafts_repository::shelf(transaction, claim.space).map_err(translate)?;
            let new = decide(&shelf);
            if new.iter().any(|draft| draft.record().ticket != Some(claim.ticket())) {
                return Err(QueueError::Lost);
            }
            drafts_repository::insert(transaction, claim.space, &new).map_err(|error| match error {
                DraftRepositoryError::StaleTicket => QueueError::Lost,
                DraftRepositoryError::DuplicateId => QueueError::DuplicateId,
                other => QueueError::Storage(other.to_string()),
            })?;
            run_sql(
                transaction,
                "UPDATE job SET state = 'done', lease_until = NULL, updated_at = ?2 WHERE id = ?1",
                params![claim.job.to_string(), millis(at)],
            )
        })
    }

    fn release(&self, claim: &Claim, release: Release, at: OffsetDateTime) -> Outcome<()> {
        let (state, failure) = match release {
            Release::Retry => (JobState::Pending, None),
            Release::Hold(failure) => (JobState::Pending, Some(failure)),
            Release::Drop(failure) => (JobState::Cancelled, Some(failure)),
        };
        self.transaction(|transaction| {
            owned(transaction, claim)?;
            run_sql(
                transaction,
                "UPDATE job SET state = ?2, failure = ?3, lease_until = NULL, updated_at = ?4 WHERE id = ?1",
                params![
                    claim.job.to_string(),
                    state_text(state),
                    failure.map(failure_text),
                    millis(at)
                ],
            )?;
            run_sql(transaction, DISCARD_STAGED_OF, [claim.item.to_string()])
        })
    }

    fn hold(&self, space: SpaceId, run: SyncRunId, failure: Failure, at: OffsetDateTime) -> Outcome<()> {
        self.in_run(space, run, |transaction| {
            run_sql(
                transaction,
                "UPDATE job SET failure = ?2, updated_at = ?3 WHERE run_id = ?1 AND state = 'pending' \
                 AND failure IS NULL",
                params![run.to_string(), failure_text(failure), millis(at)],
            )
        })
    }

    fn cancel(&self, space: SpaceId, run: SyncRunId, at: OffsetDateTime) -> Outcome<()> {
        self.in_run(space, run, |transaction| {
            run_sql(
                transaction,
                "UPDATE job SET state = 'cancelled', failure = NULL, lease_until = NULL, updated_at = ?2 \
                 WHERE run_id = ?1 AND state IN ('pending', 'running')",
                params![run.to_string(), millis(at)],
            )?;
            run_sql(transaction, DISCARD_STAGED, [])
        })
    }

    fn resume(&self, space: SpaceId, run: SyncRunId, at: OffsetDateTime) -> Outcome<()> {
        self.in_run(space, run, |transaction| {
            run_sql(
                transaction,
                "UPDATE job SET failure = NULL, updated_at = ?2 WHERE run_id = ?1 AND state = 'pending'",
                params![run.to_string(), millis(at)],
            )
        })
    }

    fn recover(&self, at: OffsetDateTime) -> Outcome<usize> {
        self.transaction(|transaction| {
            let recovered = transaction
                .execute(
                    "UPDATE job SET state = 'pending', lease_until = NULL, updated_at = ?1, \
                     failure = CASE WHEN attempts >= ?2 THEN 'interrupted' END WHERE state = 'running'",
                    params![millis(at), MAX_ATTEMPTS],
                )
                .map_err(translate)?;
            run_sql(transaction, DISCARD_STAGED, [])?;
            Ok(recovered)
        })
    }

    fn run(&self, space: SpaceId, run: SyncRunId) -> Outcome<Run> {
        let mut connection = self.database.connection();
        let transaction = connection.transaction().map_err(translate)?;
        let created_at = started(&transaction, space, run)?;
        let sql = format!("SELECT {TASK} FROM {TASKS} WHERE job.run_id = ?1 ORDER BY item.position");
        let mut statement = transaction.prepare(&sql).map_err(translate)?;
        let rows = statement.query_map([run.to_string()], read_task).map_err(translate)?;
        Ok(Run {
            id: run,
            space,
            created_at,
            tasks: rows.collect::<rusqlite::Result<_>>().map_err(translate)?,
        })
    }

    fn runs(&self, space: SpaceId) -> Outcome<Vec<SyncRunId>> {
        let connection = self.database.connection();
        let mut statement = connection
            .prepare("SELECT id FROM sync_run WHERE space_id = ?1 ORDER BY created_at, id")
            .map_err(translate)?;
        let rows = statement
            .query_map([space.to_string()], |row| parsed(row, 0))
            .map_err(translate)?;
        rows.collect::<rusqlite::Result<_>>().map_err(translate)
    }
}

const DISCARD_STAGED_OF: &str = "DELETE FROM card_draft WHERE state = 'proposed' AND item_id = ?1";

fn run_sql(connection: &Connection, sql: &str, params: impl Params) -> Outcome<()> {
    connection.execute(sql, params).map_err(translate)?;
    Ok(())
}

fn exists(connection: &Connection, sql: &str, params: impl Params) -> Outcome<bool> {
    let found = connection.query_row(sql, params, |_| Ok(())).optional();
    Ok(found.map_err(translate)?.is_some())
}

fn started(connection: &Connection, space: SpaceId, run: SyncRunId) -> Outcome<OffsetDateTime> {
    let found = connection
        .query_row(
            "SELECT created_at FROM sync_run WHERE id = ?1 AND space_id = ?2",
            [run.to_string(), space.to_string()],
            |row| instant(row, 0),
        )
        .optional();
    found.map_err(translate)?.ok_or(QueueError::NotFound)
}

// The attempt number fences out a worker whose lease was taken over.
fn owned(connection: &Connection, claim: &Claim) -> Outcome<()> {
    let held = exists(
        connection,
        "SELECT 1 FROM job WHERE id = ?1 AND space_id = ?2 AND run_id = ?3 AND item_id = ?4 AND state = 'running' \
         AND attempts = ?5",
        params![
            claim.job.to_string(),
            claim.space.to_string(),
            claim.run.to_string(),
            claim.item.to_string(),
            claim.attempt,
        ],
    )?;
    held.then_some(()).ok_or(QueueError::Lost)
}

fn read_task(row: &Row<'_>) -> rusqlite::Result<Task> {
    let job: JobId = parsed(row, 0)?;
    let item: SyncItemId = parsed(row, 1)?;
    let excerpt = ExcerptRef {
        source: parsed(row, 2)?,
        hash: parsed(row, 3)?,
    };
    let state: String = row.get(4)?;
    let state = [
        JobState::Pending,
        JobState::Running,
        JobState::Done,
        JobState::Cancelled,
    ]
    .into_iter()
    .find(|known| state_text(*known) == state)
    .ok_or_else(|| invalid(4))?;
    let failure = match row.get::<_, Option<String>>(5)? {
        None => None,
        Some(text) => Some(
            FAILURES
                .into_iter()
                .find(|known| failure_text(*known) == text)
                .ok_or_else(|| invalid(5))?,
        ),
    };
    let lease_until = match row.get::<_, Option<i64>>(7)? {
        None => None,
        Some(_) => Some(instant(row, 7)?),
    };
    Ok(Task {
        job,
        item,
        excerpt,
        state,
        failure,
        attempts: row.get(6)?,
        lease_until,
    })
}

const FAILURES: [Failure; 11] = [
    Failure::Quota,
    Failure::TimedOut,
    Failure::Unavailable,
    Failure::NotAuthenticated,
    Failure::UnknownProvider,
    Failure::InvalidResponse,
    Failure::TooLarge,
    Failure::OffSchema,
    Failure::Failed,
    Failure::SourceGone,
    Failure::Interrupted,
];

fn failure_text(failure: Failure) -> &'static str {
    match failure {
        Failure::Quota => "quota",
        Failure::TimedOut => "timed_out",
        Failure::Unavailable => "unavailable",
        Failure::NotAuthenticated => "not_authenticated",
        Failure::UnknownProvider => "unknown_provider",
        Failure::InvalidResponse => "invalid_response",
        Failure::TooLarge => "too_large",
        Failure::OffSchema => "off_schema",
        Failure::Failed => "failed",
        Failure::SourceGone => "source_gone",
        Failure::Interrupted => "interrupted",
    }
}

fn state_text(state: JobState) -> &'static str {
    match state {
        JobState::Pending => "pending",
        JobState::Running => "running",
        JobState::Done => "done",
        JobState::Cancelled => "cancelled",
    }
}

fn translate(error: Error) -> QueueError {
    let code = match &error {
        Error::SqliteFailure(failure, _) => Some(failure.extended_code),
        _ => None,
    };
    match code {
        Some(ffi::SQLITE_CONSTRAINT_PRIMARYKEY | ffi::SQLITE_CONSTRAINT_UNIQUE) => QueueError::DuplicateId,
        _ => QueueError::Storage(error.to_string()),
    }
}
