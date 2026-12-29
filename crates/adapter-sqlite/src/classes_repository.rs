use classes::{ClassEvent, ClassNote, ClassRepository, ClassRepositoryError, ClassRule, EventKey, SelectedCalendar};
use kernel::ClassId;
use rusqlite::{Connection, Error, Params, Row, params};

use crate::Database;
use crate::values::{instant, millis, parsed};

const EVENT: &str = "id, calendar_id, event_id, title, starts_at, ends_at, all_day, removed, chosen_space_id, \
                     note_id, note_space_id, reserved_note_id, reserved_space_id";
const MARKED: &str = "(SELECT min(space_id) FROM annotation_class WHERE class_id = class_event.id)";

#[derive(Debug, Clone)]
pub struct SqliteClasses {
    database: Database,
}

impl SqliteClasses {
    pub(crate) fn new(database: Database) -> Self {
        Self { database }
    }

    fn select<T>(
        &self,
        sql: &str,
        params: impl Params,
        read: fn(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, ClassRepositoryError> {
        let connection = self.database.connection();
        let mut statement = connection.prepare(sql).map_err(translate)?;
        let rows = statement.query_map(params, read).map_err(translate)?;
        rows.map(|row| row.map_err(translate)).collect()
    }

    fn atomically(&self, write: impl FnOnce(&Connection) -> rusqlite::Result<()>) -> Result<(), ClassRepositoryError> {
        let mut connection = self.database.connection();
        let transaction = connection.transaction().map_err(translate)?;
        write(&transaction).map_err(translate)?;
        transaction.commit().map_err(translate)
    }
}

impl ClassRepository for SqliteClasses {
    fn rules(&self) -> Result<Vec<ClassRule>, ClassRepositoryError> {
        let sql = "SELECT space_id, prefix FROM class_rule ORDER BY space_id, prefix";
        self.select(sql, [], |row| {
            Ok(ClassRule {
                study: parsed(row, 0)?,
                prefix: row.get(1)?,
            })
        })
    }

    fn replace_rules(&self, rules: &[ClassRule]) -> Result<(), ClassRepositoryError> {
        self.atomically(|connection| {
            connection.execute("DELETE FROM class_rule", [])?;
            for rule in rules {
                connection.execute(
                    "INSERT INTO class_rule (space_id, prefix) VALUES (?1, ?2)",
                    [rule.study.to_string(), rule.prefix.clone()],
                )?;
            }
            Ok(())
        })
    }

    fn calendars(&self) -> Result<Vec<SelectedCalendar>, ClassRepositoryError> {
        let sql = "SELECT id, cursor, window_until FROM calendar_source ORDER BY id";
        self.select(sql, [], |row| {
            Ok(SelectedCalendar {
                id: row.get(0)?,
                cursor: row.get(1)?,
                until: optional_instant(row, 2)?,
            })
        })
    }

    fn replace_calendars(&self, calendars: &[SelectedCalendar]) -> Result<(), ClassRepositoryError> {
        self.atomically(|connection| {
            connection.execute("DELETE FROM calendar_source", [])?;
            for calendar in calendars {
                connection.execute(
                    "INSERT INTO calendar_source (id, cursor, window_until) VALUES (?1, ?2, ?3)",
                    params![calendar.id, calendar.cursor, calendar.until.map(millis)],
                )?;
            }
            Ok(())
        })
    }

    fn event(&self, id: ClassId) -> Result<Option<ClassEvent>, ClassRepositoryError> {
        let sql = format!("SELECT {EVENT}, {MARKED} FROM class_event WHERE id = ?1");
        Ok(self.select(&sql, [id.to_string()], read_event)?.pop())
    }

    fn events(&self) -> Result<Vec<ClassEvent>, ClassRepositoryError> {
        self.select(
            &format!("SELECT {EVENT}, {MARKED} FROM class_event ORDER BY id"),
            [],
            read_event,
        )
    }

    fn apply(
        &self,
        saved: &[ClassEvent],
        deleted: &[ClassId],
        cursor: Option<&SelectedCalendar>,
    ) -> Result<(), ClassRepositoryError> {
        self.atomically(|connection| {
            for id in deleted {
                let marked = "EXISTS (SELECT 1 FROM annotation_class WHERE class_id = ?1)";
                for sql in [
                    format!("UPDATE class_event SET removed = 1 WHERE id = ?1 AND {marked}"),
                    format!("DELETE FROM class_event WHERE id = ?1 AND NOT {marked}"),
                ] {
                    connection.execute(&sql, [id.to_string()])?;
                }
            }
            for event in saved {
                save(connection, event)?;
            }
            if let Some(cursor) = cursor {
                connection.execute(
                    "UPDATE calendar_source SET cursor = ?2, window_until = ?3 WHERE id = ?1",
                    params![cursor.id, cursor.cursor, cursor.until.map(millis)],
                )?;
            }
            Ok(())
        })
    }
}

fn save(connection: &Connection, event: &ClassEvent) -> rusqlite::Result<()> {
    let sql = format!(
        "INSERT INTO class_event ({EVENT}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13) \
         ON CONFLICT (id) DO UPDATE SET calendar_id = excluded.calendar_id, event_id = excluded.event_id, \
         title = excluded.title, starts_at = excluded.starts_at, ends_at = excluded.ends_at, \
         all_day = excluded.all_day, removed = excluded.removed, chosen_space_id = excluded.chosen_space_id, \
         note_id = excluded.note_id, note_space_id = excluded.note_space_id, \
         reserved_note_id = excluded.reserved_note_id, reserved_space_id = excluded.reserved_space_id"
    );
    let note = |held: Option<ClassNote>| held.map(|held| held.note.to_string());
    let study = |held: Option<ClassNote>| held.map(|held| held.study.to_string());
    connection.execute(
        &sql,
        params![
            event.id.to_string(),
            event.key.calendar,
            event.key.event,
            event.title,
            millis(event.start),
            millis(event.end),
            event.all_day,
            event.removed,
            event.chosen.map(|study| study.to_string()),
            note(event.note),
            study(event.note),
            note(event.reserved),
            study(event.reserved),
        ],
    )?;
    Ok(())
}

fn optional_instant(row: &Row<'_>, column: usize) -> rusqlite::Result<Option<time::OffsetDateTime>> {
    let held: Option<i64> = row.get(column)?;
    held.map(|_| instant(row, column)).transpose()
}

fn class_note(row: &Row<'_>, column: usize) -> rusqlite::Result<Option<ClassNote>> {
    if row.get::<_, Option<String>>(column)?.is_none() {
        return Ok(None);
    }
    Ok(Some(ClassNote {
        note: parsed(row, column)?,
        study: parsed(row, column + 1)?,
    }))
}

fn read_event(row: &Row<'_>) -> rusqlite::Result<ClassEvent> {
    let chosen: Option<String> = row.get(8)?;
    Ok(ClassEvent {
        id: parsed(row, 0)?,
        key: EventKey {
            calendar: row.get(1)?,
            event: row.get(2)?,
        },
        title: row.get(3)?,
        start: instant(row, 4)?,
        end: instant(row, 5)?,
        all_day: row.get(6)?,
        removed: row.get(7)?,
        chosen: chosen.map(|_| parsed(row, 8)).transpose()?,
        note: class_note(row, 9)?,
        reserved: class_note(row, 11)?,
        marked: row.get::<_, Option<String>>(13)?.map(|_| parsed(row, 13)).transpose()?,
    })
}

fn translate(error: Error) -> ClassRepositoryError {
    ClassRepositoryError::Storage(error.to_string())
}
