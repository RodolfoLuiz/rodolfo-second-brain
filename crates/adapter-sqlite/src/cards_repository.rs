use std::collections::BTreeSet;
use std::str::FromStr;
use std::time::Duration;

use cards::{
    Answer, Card, CardContent, CardImages, CardImagesError, CardRepository, CardRepositoryError, CardState, Commit,
    Due, Entry, Face, Interval, LearningStep, LogEntry, MemoryModel, MemoryState, Rating, Retention, StudyDay,
    StudyOptions, UnitId,
};
use kernel::{CardId, Sha256, SpaceId};
use rusqlite::{
    Connection, Error, OptionalExtension, Params, Row, Transaction, TransactionBehavior, ffi, params, params_from_iter,
};

use crate::Database;
use crate::values::{instant, invalid, millis, parsed};

const CARD: &str = "id, space_id, kind, front, back, source, suspended, created_at, updated_at, deleted_at, revision";
const STATE: &str = "card_id, face, stability, difficulty, short_stability, model_id, last_review_at, step_seconds, \
                     interval_days, due_at, due_day";
const LOG: &str = "id, space_id, card_id, face, seq, kind, at, study_day, rating, response_ms, \
                   previous_step_seconds, previous_days, step_seconds, interval_days, recall, model_id, undoes";

type Outcome<T> = Result<T, CardRepositoryError>;

#[derive(Debug, Clone)]
pub struct SqliteCards {
    database: Database,
}

impl SqliteCards {
    pub(crate) fn new(database: Database) -> Self {
        Self { database }
    }

    fn transaction<T>(&self, work: impl FnOnce(&Transaction<'_>) -> Outcome<T>) -> Outcome<T> {
        let mut connection = self.database.connection();
        // Taking the write lock up front lets the busy timeout apply instead of failing on upgrade.
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(translate)?;
        let value = work(&transaction)?;
        transaction.commit().map_err(translate)?;
        Ok(value)
    }

    fn query<T>(&self, sql: &str, params: impl Params, read: fn(&Row<'_>) -> rusqlite::Result<T>) -> Outcome<Vec<T>> {
        let connection = self.database.connection();
        let mut statement = connection.prepare(sql).map_err(translate)?;
        let rows = statement.query_map(params, read).map_err(translate)?;
        rows.collect::<rusqlite::Result<_>>().map_err(translate)
    }
}

impl CardImages for SqliteCards {
    fn holds_image(&self, space: SpaceId, hash: Sha256) -> Result<bool, CardImagesError> {
        let sql = "SELECT 1 FROM card_image WHERE space_id = ?1 AND sha256 = ?2 \
                   UNION ALL SELECT 1 FROM draft_image WHERE space_id = ?1 AND sha256 = ?2";
        let params = [space.to_string(), hash.to_string()];
        exists(&self.database.connection(), sql, params).map_err(|error| CardImagesError(error.to_string()))
    }
}

impl CardRepository for SqliteCards {
    fn insert(&self, card: &Card) -> Outcome<()> {
        insert_card(&self.database.connection(), card).map_err(translate)
    }

    fn update(&self, card: &Card, expected: u64) -> Outcome<()> {
        let (kind, front, back) = content_columns(&card.content);
        self.transaction(|transaction| {
            let changed = transaction
                .execute(
                    "UPDATE card SET kind = ?4, front = ?5, back = ?6, suspended = ?7, updated_at = ?8, \
                     deleted_at = ?9, revision = ?10 WHERE id = ?1 AND space_id = ?2 AND revision = ?3",
                    params![
                        card.id.to_string(),
                        card.space.to_string(),
                        integer(expected),
                        kind,
                        front,
                        back,
                        card.suspended,
                        millis(card.updated_at),
                        card.deleted_at.map(millis),
                        integer(card.revision),
                    ],
                )
                .map_err(translate)?;
            if changed > 0 {
                return Ok(());
            }
            revision_of(transaction, card.space, card.id)?;
            Err(CardRepositoryError::Conflict)
        })
    }

    fn find(&self, space: SpaceId, id: CardId) -> Outcome<Option<Card>> {
        let sql = format!("SELECT {CARD} FROM card WHERE space_id = ?1 AND id = ?2");
        Ok(self.query(&sql, [space.to_string(), id.to_string()], read_card)?.pop())
    }

    fn cards(&self, space: SpaceId) -> Outcome<Vec<Card>> {
        live_cards(&self.database.connection(), space).map_err(translate)
    }

    fn options(&self, space: SpaceId) -> Outcome<Option<StudyOptions>> {
        let sql = "SELECT retention, new_per_day, step_seconds FROM study_option WHERE space_id = ?1";
        Ok(self.query(sql, [space.to_string()], read_options)?.pop())
    }

    fn set_options(&self, space: SpaceId, options: StudyOptions) -> Outcome<()> {
        self.database
            .connection()
            .execute(
                "INSERT INTO study_option (space_id, retention, new_per_day, step_seconds) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT (space_id) DO UPDATE SET retention = excluded.retention, \
                 new_per_day = excluded.new_per_day, step_seconds = excluded.step_seconds",
                params![
                    space.to_string(),
                    options.retention.value(),
                    options.new_per_day,
                    options.step.seconds(),
                ],
            )
            .map_err(translate)?;
        Ok(())
    }

    fn states(&self, space: SpaceId) -> Outcome<Vec<(UnitId, CardState)>> {
        let sql = format!("SELECT {STATE} FROM card_state WHERE space_id = ?1 ORDER BY card_id, face");
        self.query(&sql, [space.to_string()], read_state)
    }

    fn state(&self, space: SpaceId, unit: UnitId) -> Outcome<Option<CardState>> {
        let sql = format!("SELECT {STATE} FROM card_state WHERE space_id = ?1 AND card_id = ?2 AND face = ?3");
        let params = [space.to_string(), unit.card.to_string(), face_text(unit.face)];
        Ok(self.query(&sql, params, read_state)?.pop().map(|(_, state)| state))
    }

    fn unit_history(&self, space: SpaceId, unit: UnitId) -> Outcome<Vec<LogEntry>> {
        let params = [space.to_string(), unit.card.to_string(), face_text(unit.face)];
        self.query(&unit_history_sql(), params, read_entry)
    }

    fn history(&self, space: SpaceId) -> Outcome<Vec<LogEntry>> {
        let sql = format!("SELECT {LOG} FROM review_log WHERE space_id = ?1 ORDER BY position");
        self.query(&sql, [space.to_string()], read_entry)
    }

    fn introduced(&self, space: SpaceId, day: StudyDay) -> Outcome<BTreeSet<UnitId>> {
        let sql = "SELECT card_id, face FROM review_log WHERE space_id = ?1 AND study_day = ?2 AND kind = 'answer' \
                   AND previous_step_seconds IS NULL AND previous_days IS NULL";
        let units = self.query(sql, params![space.to_string(), day.julian()], |row| read_unit(row, 0))?;
        Ok(units.into_iter().collect())
    }

    fn latest_answer(&self, spaces: &[SpaceId]) -> Outcome<Option<LogEntry>> {
        let marks = vec!["?"; spaces.len()].join(",");
        let sql = format!(
            "SELECT {LOG} FROM review_log AS entry WHERE kind = 'answer' AND space_id IN ({marks}) \
             AND NOT EXISTS (SELECT 1 FROM review_log AS undo WHERE undo.undoes = entry.id) \
             ORDER BY position DESC LIMIT 1"
        );
        let ids: Vec<String> = spaces.iter().map(ToString::to_string).collect();
        Ok(self.query(&sql, params_from_iter(ids), read_entry)?.pop())
    }

    fn record(&self, commit: Commit<'_>) -> Outcome<()> {
        let entry = commit.entry;
        self.transaction(|transaction| {
            let revision = revision_of(transaction, entry.space, entry.unit.card)?;
            if exists(
                transaction,
                "SELECT 1 FROM review_log WHERE id = ?1",
                [entry.id.to_string()],
            )? {
                return Err(CardRepositoryError::DuplicateId);
            }
            let changed = commit
                .card_revision
                .is_some_and(|expected| integer(expected) != revision);
            if changed || integer(entry.seq) != last_seq(transaction, entry.unit)? + 1 {
                return Err(CardRepositoryError::Conflict);
            }
            keep_model(transaction, commit.model, millis(entry.at))?;
            append(transaction, entry)?;
            match commit.state {
                Some(state) => write_state(transaction, entry.space, entry.unit, state),
                None => remove_state(transaction, entry.unit),
            }
        })
    }

    fn save_state(
        &self,
        space: SpaceId,
        unit: UnitId,
        seq: u64,
        state: &CardState,
        model: &MemoryModel,
    ) -> Outcome<()> {
        self.transaction(|transaction| {
            revision_of(transaction, space, unit.card)?;
            if integer(seq) != last_seq(transaction, unit)? {
                return Err(CardRepositoryError::Conflict);
            }
            keep_model(transaction, model, millis(state.last_review))?;
            write_state(transaction, space, unit, state)
        })
    }
}

fn unit_history_sql() -> String {
    format!("SELECT {LOG} FROM review_log WHERE space_id = ?1 AND card_id = ?2 AND face = ?3 ORDER BY +position")
}

pub(crate) fn insert_card(connection: &Connection, card: &Card) -> rusqlite::Result<()> {
    let (kind, front, back) = content_columns(&card.content);
    let sql = format!("INSERT INTO card ({CARD}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)");
    connection.execute(
        &sql,
        params![
            card.id.to_string(),
            card.space.to_string(),
            kind,
            front,
            back,
            card.source.as_ref().map(ToString::to_string),
            card.suspended,
            millis(card.created_at),
            millis(card.updated_at),
            card.deleted_at.map(millis),
            integer(card.revision),
        ],
    )?;
    Ok(())
}

pub(crate) fn live_cards(connection: &Connection, space: SpaceId) -> rusqlite::Result<Vec<Card>> {
    let sql = format!("SELECT {CARD} FROM card WHERE space_id = ?1 AND deleted_at IS NULL ORDER BY created_at, id");
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map([space.to_string()], read_card)?;
    rows.collect()
}

fn exists(connection: &Connection, sql: &str, params: impl Params) -> Outcome<bool> {
    let found = connection.query_row(sql, params, |_| Ok(())).optional();
    Ok(found.map_err(translate)?.is_some())
}

fn revision_of(connection: &Connection, space: SpaceId, card: CardId) -> Outcome<i64> {
    let found = connection
        .query_row(
            "SELECT revision FROM card WHERE space_id = ?1 AND id = ?2",
            [space.to_string(), card.to_string()],
            |row| row.get(0),
        )
        .optional();
    found.map_err(translate)?.ok_or(CardRepositoryError::NotFound)
}

fn last_seq(connection: &Connection, unit: UnitId) -> Outcome<i64> {
    connection
        .query_row(
            "SELECT coalesce(max(seq), 0) FROM review_log WHERE card_id = ?1 AND face = ?2",
            [unit.card.to_string(), face_text(unit.face)],
            |row| row.get(0),
        )
        .map_err(translate)
}

pub(crate) fn keep_model(connection: &Connection, model: &MemoryModel, at: i64) -> Outcome<()> {
    let parameters: Vec<String> = model.parameters.iter().map(ToString::to_string).collect();
    let parameters = parameters.join(" ");
    let stored: Option<(String, String)> = connection
        .query_row(
            "SELECT algorithm, parameters FROM memory_model WHERE id = ?1",
            [model.id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(translate)?;
    match stored {
        Some((algorithm, known)) if algorithm == model.algorithm && known == parameters => Ok(()),
        Some(_) => Err(CardRepositoryError::Storage(
            "o modelo já existe com outros parâmetros".to_owned(),
        )),
        None => {
            connection
                .execute(
                    "INSERT INTO memory_model (id, algorithm, parameters, created_at) VALUES (?1, ?2, ?3, ?4)",
                    params![model.id.as_str(), model.algorithm, parameters, at],
                )
                .map_err(translate)?;
            Ok(())
        }
    }
}

pub(crate) fn read_model(connection: &Connection, id: &str) -> rusqlite::Result<MemoryModel> {
    let sql = "SELECT algorithm, parameters FROM memory_model WHERE id = ?1";
    connection.query_row(sql, [id], |row| {
        let parameters: String = row.get(1)?;
        let parameters = parameters.split_whitespace().map(str::parse).collect::<Result<_, _>>();
        Ok(MemoryModel {
            id: id.parse().map_err(|_| invalid(0))?,
            algorithm: row.get(0)?,
            parameters: parameters.map_err(|_| invalid(1))?,
        })
    })
}

fn append(connection: &Connection, entry: &LogEntry) -> Outcome<()> {
    let answer = match &entry.entry {
        Entry::Answer(answer) => Some(answer),
        Entry::Undo { .. } => None,
    };
    let undoes = match entry.entry {
        Entry::Undo { answer } => Some(answer.to_string()),
        Entry::Answer(_) => None,
    };
    let (previous_step, previous_days) = interval_columns(answer.and_then(|answer| answer.previous));
    let (step, days) = interval_columns(answer.map(|answer| answer.interval));
    let sql = format!(
        "INSERT INTO review_log (position, {LOG}) VALUES \
         ((SELECT coalesce(max(position), 0) + 1 FROM review_log), \
         ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)"
    );
    connection
        .execute(
            &sql,
            params![
                entry.id.to_string(),
                entry.space.to_string(),
                entry.unit.card.to_string(),
                face_text(entry.unit.face),
                integer(entry.seq),
                if answer.is_some() { "answer" } else { "undo" },
                millis(entry.at),
                entry.study_day.julian(),
                answer.map(|answer| rating_text(answer.rating)),
                answer.map(|answer| i64::try_from(answer.response_time.as_millis()).unwrap_or(i64::MAX)),
                previous_step,
                previous_days,
                step,
                days,
                answer.and_then(|answer| answer.recall).map(f64::from),
                answer.map(|answer| answer.model.as_str()),
                undoes,
            ],
        )
        .map_err(translate)?;
    Ok(())
}

fn write_state(connection: &Connection, space: SpaceId, unit: UnitId, state: &CardState) -> Outcome<()> {
    let (step, days) = interval_columns(Some(state.interval));
    let (due_at, due_day) = match state.due {
        Due::At(at) => (Some(millis(at)), None),
        Due::Day(day) => (None, Some(day.julian())),
    };
    connection
        .execute(
            "INSERT OR REPLACE INTO card_state (card_id, space_id, face, stability, difficulty, short_stability, \
             model_id, last_review_at, step_seconds, interval_days, due_at, due_day) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                unit.card.to_string(),
                space.to_string(),
                face_text(unit.face),
                f64::from(state.memory.stability),
                f64::from(state.memory.difficulty),
                f64::from(state.memory.short_stability),
                state.model.as_str(),
                millis(state.last_review),
                step,
                days,
                due_at,
                due_day,
            ],
        )
        .map_err(translate)?;
    Ok(())
}

fn remove_state(connection: &Connection, unit: UnitId) -> Outcome<()> {
    connection
        .execute(
            "DELETE FROM card_state WHERE card_id = ?1 AND face = ?2",
            [unit.card.to_string(), face_text(unit.face)],
        )
        .map_err(translate)?;
    Ok(())
}

fn translate(error: Error) -> CardRepositoryError {
    let code = match &error {
        Error::SqliteFailure(failure, _) => Some(failure.extended_code),
        _ => None,
    };
    match code {
        Some(ffi::SQLITE_CONSTRAINT_PRIMARYKEY | ffi::SQLITE_CONSTRAINT_UNIQUE) => CardRepositoryError::DuplicateId,
        Some(ffi::SQLITE_CONSTRAINT_FOREIGNKEY) => CardRepositoryError::NotFound,
        _ => CardRepositoryError::Storage(error.to_string()),
    }
}

fn integer(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

pub(crate) fn content_columns(content: &CardContent) -> (&'static str, &str, Option<&str>) {
    match content {
        CardContent::Basic { front, back } => ("basic", front, Some(back)),
        CardContent::Reversible { front, back } => ("reversible", front, Some(back)),
        CardContent::Cloze { text } => ("cloze", text, None),
    }
}

fn face_text(face: Face) -> String {
    match face {
        Face::Forward => "forward".to_owned(),
        Face::Reverse => "reverse".to_owned(),
        Face::Cloze(number) => format!("cloze:{number}"),
    }
}

fn rating_text(rating: Rating) -> &'static str {
    match rating {
        Rating::Again => "again",
        Rating::Hard => "hard",
        Rating::Good => "good",
        Rating::Easy => "easy",
    }
}

fn interval_columns(interval: Option<Interval>) -> (Option<u32>, Option<u32>) {
    match interval {
        Some(Interval::Step { seconds }) => (Some(seconds), None),
        Some(Interval::Days(days)) => (None, Some(days)),
        None => (None, None),
    }
}

fn read_interval(row: &Row<'_>, step: usize, days: usize) -> rusqlite::Result<Option<Interval>> {
    let seconds: Option<u32> = row.get(step)?;
    let count: Option<u32> = row.get(days)?;
    Ok(match (seconds, count) {
        (Some(seconds), None) => Some(Interval::Step { seconds }),
        (None, Some(days)) => Some(Interval::Days(days)),
        _ => None,
    })
}

fn required<T>(value: Option<T>, column: usize) -> rusqlite::Result<T> {
    value.ok_or_else(|| invalid(column))
}

fn read_unit(row: &Row<'_>, first: usize) -> rusqlite::Result<UnitId> {
    let face: String = row.get(first + 1)?;
    let face = match face.as_str() {
        "forward" => Face::Forward,
        "reverse" => Face::Reverse,
        other => {
            let number = other.strip_prefix("cloze:").and_then(|number| number.parse().ok());
            Face::Cloze(required(number, first + 1)?)
        }
    };
    Ok(UnitId {
        card: parsed(row, first)?,
        face,
    })
}

fn read_day(row: &Row<'_>, column: usize) -> rusqlite::Result<StudyDay> {
    required(StudyDay::from_julian(row.get(column)?), column)
}

fn real(row: &Row<'_>, column: usize) -> rusqlite::Result<f32> {
    Ok(row.get::<_, f64>(column)? as f32)
}

fn read_options(row: &Row<'_>) -> rusqlite::Result<StudyOptions> {
    let seconds: u32 = row.get(2)?;
    Ok(StudyOptions {
        retention: Retention::new(row.get(0)?).map_err(|_| invalid(0))?,
        new_per_day: row.get(1)?,
        step: LearningStep::new(time::Duration::seconds(seconds.into())).map_err(|_| invalid(2))?,
    })
}

pub(crate) fn read_content(row: &Row<'_>, first: usize) -> rusqlite::Result<CardContent> {
    let kind: String = row.get(first)?;
    let front: String = row.get(first + 1)?;
    let back: Option<String> = row.get(first + 2)?;
    Ok(match (kind.as_str(), back) {
        ("basic", Some(back)) => CardContent::Basic { front, back },
        ("reversible", Some(back)) => CardContent::Reversible { front, back },
        ("cloze", None) => CardContent::Cloze { text: front },
        _ => return Err(invalid(first)),
    })
}

fn read_card(row: &Row<'_>) -> rusqlite::Result<Card> {
    let content = read_content(row, 2)?;
    let source = match row.get::<_, Option<String>>(5)? {
        None => None,
        Some(_) => Some(parsed(row, 5)?),
    };
    let deleted_at = match row.get::<_, Option<i64>>(9)? {
        None => None,
        Some(_) => Some(instant(row, 9)?),
    };
    Ok(Card {
        id: parsed(row, 0)?,
        space: parsed(row, 1)?,
        content,
        source,
        suspended: row.get(6)?,
        created_at: instant(row, 7)?,
        updated_at: instant(row, 8)?,
        deleted_at,
        revision: u64::try_from(row.get::<_, i64>(10)?).map_err(|_| invalid(10))?,
    })
}

fn read_state(row: &Row<'_>) -> rusqlite::Result<(UnitId, CardState)> {
    let due = match row.get::<_, Option<i64>>(9)? {
        Some(_) => Due::At(instant(row, 9)?),
        None => Due::Day(read_day(row, 10)?),
    };
    let state = CardState {
        memory: MemoryState {
            stability: real(row, 2)?,
            difficulty: real(row, 3)?,
            short_stability: real(row, 4)?,
        },
        model: parsed(row, 5)?,
        last_review: instant(row, 6)?,
        interval: required(read_interval(row, 7, 8)?, 7)?,
        due,
    };
    Ok((read_unit(row, 0)?, state))
}

fn read_entry(row: &Row<'_>) -> rusqlite::Result<LogEntry> {
    let kind: String = row.get(5)?;
    let entry = if kind == "undo" {
        Entry::Undo {
            answer: parsed(row, 16)?,
        }
    } else {
        let rating: String = row.get(8)?;
        let rating = Rating::ALL.into_iter().find(|known| rating_text(*known) == rating);
        let response = u64::try_from(row.get::<_, i64>(9)?).map_err(|_| invalid(9))?;
        Entry::Answer(Answer {
            rating: required(rating, 8)?,
            response_time: Duration::from_millis(response),
            previous: read_interval(row, 10, 11)?,
            interval: required(read_interval(row, 12, 13)?, 12)?,
            recall: row.get::<_, Option<f64>>(14)?.map(|recall| recall as f32),
            model: FromStr::from_str(&row.get::<_, String>(15)?).map_err(|_| invalid(15))?,
        })
    };
    Ok(LogEntry {
        id: parsed(row, 0)?,
        space: parsed(row, 1)?,
        unit: read_unit(row, 2)?,
        seq: u64::try_from(row.get::<_, i64>(4)?).map_err(|_| invalid(4))?,
        at: instant(row, 6)?,
        study_day: read_day(row, 7)?,
        entry,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every card shown reads this, so it must not walk the history of the whole study.
    #[test]
    fn o_historico_de_uma_unidade_e_lido_pelo_indice_da_unidade() {
        let dir = tempfile::tempdir().expect("tempdir");
        let database = Database::open(&dir.path().join("brain.db")).expect("database");
        let connection = database.connection();
        let sql = format!("EXPLAIN QUERY PLAN {}", unit_history_sql());
        let mut statement = connection.prepare(&sql).expect("plan");
        let plan: Vec<String> = statement
            .query_map(["s", "c", "forward"], |row| row.get(3))
            .expect("rows")
            .collect::<rusqlite::Result<_>>()
            .expect("plan rows");

        assert!(
            plan.iter().any(|step| step.contains("card_id=? AND face=?")),
            "{plan:?}"
        );
    }
}
