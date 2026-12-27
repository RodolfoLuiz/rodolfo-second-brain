use cards::{
    Activation, Candidate, Cause, Comparison, Difference, Evaluation, Level, MemoryModel, ModelRepository,
    ModelRepositoryError, ModelVersion,
};
use kernel::SpaceId;
use rusqlite::{Connection, OptionalExtension, Params, Row, Transaction, TransactionBehavior, params};
use time::OffsetDateTime;

use crate::Database;
use crate::cards_repository::{keep_model, read_model};
use crate::values::{instant, invalid, millis, parsed};

const EVALUATION: &str = "space_id, at, cut_at, training, general_training, validation, active_model_id, \
                          active_log_loss, general_log_loss, general_mean, general_low, general_high, \
                          study_log_loss, study_mean, study_low, study_high, activated_model_id";
const ACTIVATION: &str = "space_id, at, cause, model_id, level, previous_model_id, previous_level";

type Outcome<T> = Result<T, ModelRepositoryError>;

#[derive(Debug, Clone)]
pub struct SqliteModels {
    database: Database,
}

fn failed(error: impl ToString) -> ModelRepositoryError {
    ModelRepositoryError::Storage(error.to_string())
}

impl SqliteModels {
    pub(crate) fn new(database: Database) -> Self {
        Self { database }
    }

    fn transaction(&self, work: impl FnOnce(&Transaction<'_>) -> Outcome<()>) -> Outcome<()> {
        let mut connection = self.database.connection();
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(failed)?;
        work(&transaction)?;
        transaction.commit().map_err(failed)
    }
}

fn query<T>(
    connection: &Connection,
    sql: &str,
    params: impl Params,
    read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Outcome<Vec<T>> {
    let mut statement = connection.prepare(sql).map_err(failed)?;
    let rows = statement.query_map(params, read).map_err(failed)?;
    rows.collect::<rusqlite::Result<_>>().map_err(failed)
}

impl ModelRepository for SqliteModels {
    fn automatic(&self, space: SpaceId) -> Outcome<bool> {
        let sql = "SELECT automatic FROM model_option WHERE space_id = ?1";
        let found = query(&self.database.connection(), sql, [space.to_string()], |row| row.get(0))?;
        Ok(found.first().copied().unwrap_or(true))
    }

    fn set_automatic(&self, space: SpaceId, on: bool) -> Outcome<()> {
        let sql = "INSERT INTO model_option (space_id, automatic) VALUES (?1, ?2) \
                   ON CONFLICT (space_id) DO UPDATE SET automatic = excluded.automatic";
        let connection = self.database.connection();
        connection
            .execute(sql, params![space.to_string(), on])
            .map_err(failed)?;
        Ok(())
    }

    fn last_attempt(&self, space: SpaceId) -> Outcome<Option<OffsetDateTime>> {
        let sql = "SELECT last_attempt_at FROM model_option WHERE space_id = ?1 AND last_attempt_at IS NOT NULL";
        let connection = self.database.connection();
        connection
            .query_row(sql, [space.to_string()], |row| instant(row, 0))
            .optional()
            .map_err(failed)
    }

    fn set_last_attempt(&self, space: SpaceId, at: OffsetDateTime) -> Outcome<()> {
        let sql = "INSERT INTO model_option (space_id, automatic, last_attempt_at) VALUES (?1, 1, ?2) \
                   ON CONFLICT (space_id) DO UPDATE SET last_attempt_at = excluded.last_attempt_at";
        let connection = self.database.connection();
        connection
            .execute(sql, params![space.to_string(), millis(at)])
            .map_err(failed)?;
        Ok(())
    }

    fn evaluations(&self, space: SpaceId) -> Outcome<Vec<Evaluation>> {
        let sql = format!("SELECT {EVALUATION} FROM model_evaluation WHERE space_id = ?1 ORDER BY position");
        let connection = self.database.connection();
        let rows = query(&connection, &sql, [space.to_string()], read_evaluation)?;
        rows.into_iter()
            .map(|(active, mut evaluation)| {
                evaluation.active = read_model(&connection, &active).map_err(failed)?;
                Ok(evaluation)
            })
            .collect()
    }

    fn activations(&self) -> Outcome<Vec<Activation>> {
        let sql = format!("SELECT {ACTIVATION} FROM model_activation ORDER BY position");
        let connection = self.database.connection();
        let rows = query(&connection, &sql, [], read_activation)?;
        rows.into_iter()
            .map(|(version, previous, mut activation)| {
                activation.version.model = read_model(&connection, &version).map_err(failed)?;
                activation.previous.model = read_model(&connection, &previous).map_err(failed)?;
                Ok(activation)
            })
            .collect()
    }

    fn activate(&self, activation: &Activation) -> Outcome<()> {
        self.transaction(|transaction| insert_activation(transaction, activation))
    }

    fn record(&self, evaluation: &Evaluation, activation: Option<&Activation>) -> Outcome<()> {
        self.transaction(|transaction| {
            keep_model(transaction, &evaluation.active, millis(evaluation.at)).map_err(failed)?;
            if let Some(activation) = activation {
                insert_activation(transaction, activation)?;
            }
            insert_evaluation(transaction, evaluation)
        })
    }
}

fn insert_evaluation(connection: &Connection, evaluation: &Evaluation) -> Outcome<()> {
    let Comparison {
        active_log_loss,
        general,
        study,
    } = evaluation.comparison;
    let sql = format!(
        "INSERT INTO model_evaluation (position, {EVALUATION}) VALUES \
         ((SELECT coalesce(max(position), 0) + 1 FROM model_evaluation), \
         ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)"
    );
    connection
        .execute(
            &sql,
            params![
                evaluation.space.to_string(),
                millis(evaluation.at),
                millis(evaluation.cut),
                evaluation.training,
                evaluation.general_training,
                evaluation.validation,
                evaluation.active.id.as_str(),
                active_log_loss,
                general.log_loss,
                general.difference.mean,
                general.difference.low,
                general.difference.high,
                study.log_loss,
                study.difference.mean,
                study.difference.low,
                study.difference.high,
                evaluation.activated.as_ref().map(|id| id.as_str()),
            ],
        )
        .map_err(failed)?;
    Ok(())
}

fn insert_activation(connection: &Connection, activation: &Activation) -> Outcome<()> {
    let at = millis(activation.at);
    keep_model(connection, &activation.version.model, at).map_err(failed)?;
    keep_model(connection, &activation.previous.model, at).map_err(failed)?;
    let sql = format!(
        "INSERT INTO model_activation (position, {ACTIVATION}) VALUES \
         ((SELECT coalesce(max(position), 0) + 1 FROM model_activation), ?1,?2,?3,?4,?5,?6,?7)"
    );
    connection
        .execute(
            &sql,
            params![
                activation.space.to_string(),
                at,
                cause_text(activation.cause),
                activation.version.model.id.as_str(),
                level_text(activation.version.level),
                activation.previous.model.id.as_str(),
                level_text(activation.previous.level),
            ],
        )
        .map_err(failed)?;
    Ok(())
}

fn cause_text(cause: Cause) -> &'static str {
    match cause {
        Cause::Evaluation => "evaluation",
        Cause::Restored => "restored",
        Cause::Pinned => "pinned",
    }
}

fn level_text(level: Level) -> &'static str {
    match level {
        Level::Default => "default",
        Level::General => "general",
        Level::Study => "study",
    }
}

fn read_candidate(row: &Row<'_>, first: usize) -> rusqlite::Result<Candidate> {
    Ok(Candidate {
        log_loss: row.get(first)?,
        difference: Difference {
            mean: row.get(first + 1)?,
            low: row.get(first + 2)?,
            high: row.get(first + 3)?,
        },
    })
}

fn unread(id: &str, column: usize) -> rusqlite::Result<MemoryModel> {
    Ok(MemoryModel {
        id: id.parse().map_err(|_| invalid(column))?,
        algorithm: String::new(),
        parameters: Vec::new(),
    })
}

fn read_evaluation(row: &Row<'_>) -> rusqlite::Result<(String, Evaluation)> {
    let active: String = row.get(6)?;
    let activated: Option<String> = row.get(16)?;
    let evaluation = Evaluation {
        space: parsed(row, 0)?,
        at: instant(row, 1)?,
        cut: instant(row, 2)?,
        training: row.get(3)?,
        general_training: row.get(4)?,
        validation: row.get(5)?,
        active: unread(&active, 6)?,
        comparison: Comparison {
            active_log_loss: row.get(7)?,
            general: read_candidate(row, 8)?,
            study: read_candidate(row, 12)?,
        },
        activated: match activated {
            None => None,
            Some(id) => Some(id.parse().map_err(|_| invalid(16))?),
        },
    };
    Ok((active, evaluation))
}

fn read_level(row: &Row<'_>, column: usize) -> rusqlite::Result<Level> {
    match row.get::<_, String>(column)?.as_str() {
        "default" => Ok(Level::Default),
        "general" => Ok(Level::General),
        "study" => Ok(Level::Study),
        _ => Err(invalid(column)),
    }
}

fn read_activation(row: &Row<'_>) -> rusqlite::Result<(String, String, Activation)> {
    let cause = match row.get::<_, String>(2)?.as_str() {
        "evaluation" => Cause::Evaluation,
        "restored" => Cause::Restored,
        "pinned" => Cause::Pinned,
        _ => return Err(invalid(2)),
    };
    let version: String = row.get(3)?;
    let previous: String = row.get(5)?;
    let activation = Activation {
        space: parsed(row, 0)?,
        at: instant(row, 1)?,
        cause,
        version: ModelVersion {
            level: read_level(row, 4)?,
            model: unread(&version, 3)?,
        },
        previous: ModelVersion {
            level: read_level(row, 6)?,
            model: unread(&previous, 5)?,
        },
    };
    Ok((version, previous, activation))
}
