use kernel::{AnnotationId, Cfi, ClassId, Sha256, SpaceId};
use reading::{
    Anchor, Annotation, Book, BookRemoval, BookRepository, BookRepositoryError, Color, Cover, CoverType, Mark, Marks,
    Removal, ShelfBook, StudyBook, Text,
};
use rusqlite::{
    Connection, Error, OptionalExtension, Params, Row, Transaction, TransactionBehavior, ffi, params, params_from_iter,
};

use crate::Database;
use crate::values::{instant, invalid, millis, parsed};

const SHELF: &str = "SELECT book.sha256, book.size, book.title, book.authors, book.language, book.cover_sha256, \
                     book.cover_type, study.space_id, study.fallback_title, study.position, study.added_at \
                     FROM study_book AS study JOIN book ON book.sha256 = study.book_sha256 WHERE study.space_id = ?1";
const ANNOTATION: &str = "id, space_id, book_sha256, kind, color, cfi, quote, quote_before, quote_after, chapter, \
                          note, created_at, updated_at, revision";
const HELD: &str = "(SELECT class_id FROM annotation_class WHERE annotation_id = annotation.id)";

type Outcome<T> = Result<T, BookRepositoryError>;

#[derive(Debug, Clone)]
pub struct SqliteBooks {
    database: Database,
}

impl SqliteBooks {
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
}

impl BookRepository for SqliteBooks {
    fn add(&self, book: &Book, study: &StudyBook) -> Outcome<ShelfBook> {
        self.transaction(|transaction| {
            let authors: Vec<&str> = book.authors.iter().map(Text::as_str).collect();
            transaction
                .execute(
                    "INSERT INTO book (sha256, size, title, authors, language, cover_sha256, cover_type) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT (sha256) DO NOTHING",
                    params![
                        book.sha256.to_string(),
                        i64::try_from(book.size).unwrap_or(i64::MAX),
                        book.title.as_ref().map(Text::as_str),
                        authors.join("\n"),
                        book.language,
                        book.cover.map(|cover| cover.sha256.to_string()),
                        book.cover.map(|cover| cover.kind.media_type()),
                    ],
                )
                .map_err(translate)?;
            transaction
                .execute(
                    "INSERT INTO study_book (space_id, book_sha256, fallback_title, position, added_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (space_id, book_sha256) DO NOTHING",
                    params![
                        study.space.to_string(),
                        study.book.to_string(),
                        study.fallback_title.as_str(),
                        study.position.as_ref().map(Cfi::as_str),
                        millis(study.added_at),
                    ],
                )
                .map_err(translate)?;
            find(transaction, study.space, study.book)?.ok_or(BookRepositoryError::NotFound)
        })
    }

    fn find(&self, space: SpaceId, book: Sha256) -> Outcome<Option<ShelfBook>> {
        find(&self.database.connection(), space, book)
    }

    fn shelf(&self, space: SpaceId) -> Outcome<Vec<ShelfBook>> {
        let sql = format!("{SHELF} ORDER BY study.added_at, study.book_sha256");
        select(&self.database.connection(), &sql, [space.to_string()], read_shelf)
    }

    fn set_position(&self, space: SpaceId, book: Sha256, position: &Cfi) -> Outcome<()> {
        let changed = self.database.connection().execute(
            "UPDATE study_book SET position = ?3 WHERE space_id = ?1 AND book_sha256 = ?2",
            params![space.to_string(), book.to_string(), position.as_str()],
        );
        match changed.map_err(translate)? {
            0 => Err(BookRepositoryError::NotFound),
            _ => Ok(()),
        }
    }

    fn insert_annotation(&self, annotation: &Annotation) -> Outcome<()> {
        let (kind, color) = mark_text(annotation.mark);
        let anchor = &annotation.anchor;
        let sql =
            format!("INSERT INTO annotation ({ANNOTATION}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)");
        self.transaction(|transaction| {
            transaction
                .execute(
                    &sql,
                    params![
                        annotation.id.to_string(),
                        annotation.space.to_string(),
                        annotation.book.to_string(),
                        kind,
                        color,
                        anchor.cfi().as_str(),
                        anchor.quote(),
                        anchor.before(),
                        anchor.after(),
                        anchor.chapter(),
                        annotation.note.as_ref().map(Text::as_str),
                        millis(annotation.created_at),
                        millis(annotation.updated_at),
                        revision(annotation.revision),
                    ],
                )
                .map_err(translate)?;
            if let Some(class) = annotation.class {
                hold(transaction, annotation.space, annotation.id, class)?;
            }
            Ok(())
        })
    }

    fn update_annotation(&self, annotation: &Annotation, expected: u64) -> Outcome<()> {
        let (kind, color) = mark_text(annotation.mark);
        let key = [
            annotation.id.to_string(),
            annotation.space.to_string(),
            annotation.book.to_string(),
        ];
        self.transaction(|transaction| {
            let changed = transaction
                .execute(
                    "UPDATE annotation SET kind = ?5, color = ?6, note = ?7, updated_at = ?8, revision = ?9 \
                     WHERE id = ?1 AND space_id = ?2 AND book_sha256 = ?3 AND revision = ?4",
                    params![
                        key[0],
                        key[1],
                        key[2],
                        revision(expected),
                        kind,
                        color,
                        annotation.note.as_ref().map(Text::as_str),
                        millis(annotation.updated_at),
                        revision(annotation.revision),
                    ],
                )
                .map_err(translate)?;
            if changed > 0 {
                return Ok(());
            }
            let exists: bool = transaction
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM annotation WHERE id = ?1 AND space_id = ?2 AND book_sha256 = ?3)",
                    params_from_iter(&key),
                    |row| row.get(0),
                )
                .map_err(translate)?;
            Err(if exists {
                BookRepositoryError::Conflict
            } else {
                BookRepositoryError::NotFound
            })
        })
    }

    fn annotation(&self, space: SpaceId, id: AnnotationId) -> Outcome<Option<Annotation>> {
        let sql = format!("SELECT {ANNOTATION}, {HELD} FROM annotation WHERE space_id = ?1 AND id = ?2");
        let params = [space.to_string(), id.to_string()];
        Ok(select(&self.database.connection(), &sql, params, read_annotation)?.pop())
    }

    fn annotations(&self, space: SpaceId, book: Sha256) -> Outcome<Vec<Annotation>> {
        let sql = format!(
            "SELECT {ANNOTATION}, {HELD} FROM annotation WHERE space_id = ?1 AND book_sha256 = ?2 \
             ORDER BY created_at, id"
        );
        let params = [space.to_string(), book.to_string()];
        select(&self.database.connection(), &sql, params, read_annotation)
    }

    fn remove_annotation(&self, space: SpaceId, id: AnnotationId, with_note: bool) -> Outcome<Removal> {
        let key = [space.to_string(), id.to_string()];
        self.transaction(|transaction| {
            let noted: Option<bool> = transaction
                .query_row(
                    "SELECT note IS NOT NULL FROM annotation WHERE space_id = ?1 AND id = ?2",
                    params_from_iter(&key),
                    |row| row.get(0),
                )
                .optional()
                .map_err(translate)?;
            if noted.ok_or(BookRepositoryError::NotFound)? && !with_note {
                return Ok(Removal::KeptForNote);
            }
            transaction
                .execute(
                    "DELETE FROM annotation WHERE space_id = ?1 AND id = ?2",
                    params_from_iter(&key),
                )
                .map_err(translate)?;
            Ok(Removal::Removed)
        })
    }

    fn assign(&self, space: SpaceId, id: AnnotationId, class: Option<ClassId>) -> Outcome<()> {
        let key = [space.to_string(), id.to_string()];
        self.transaction(|transaction| {
            let exists: bool = transaction
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM annotation WHERE space_id = ?1 AND id = ?2)",
                    params_from_iter(&key),
                    |row| row.get(0),
                )
                .map_err(translate)?;
            if !exists {
                return Err(BookRepositoryError::NotFound);
            }
            match class {
                Some(class) => hold(transaction, space, id, class),
                None => transaction
                    .execute(
                        "DELETE FROM annotation_class WHERE space_id = ?1 AND annotation_id = ?2",
                        params_from_iter(&key),
                    )
                    .map(drop)
                    .map_err(translate),
            }
        })
    }

    fn class_annotations(&self, space: SpaceId, class: ClassId) -> Outcome<Vec<Annotation>> {
        let sql = format!(
            "SELECT {ANNOTATION}, {HELD} FROM annotation WHERE space_id = ?1 AND id IN \
             (SELECT annotation_id FROM annotation_class WHERE class_id = ?2) ORDER BY created_at, id"
        );
        let params = [space.to_string(), class.to_string()];
        select(&self.database.connection(), &sql, params, read_annotation)
    }

    fn last_book(&self, space: SpaceId, class: ClassId) -> Outcome<Option<Sha256>> {
        let sql = "SELECT book_sha256 FROM class_book WHERE space_id = ?1 AND class_id = ?2";
        let params = [space.to_string(), class.to_string()];
        Ok(select(&self.database.connection(), sql, params, |row| parsed(row, 0))?.pop())
    }

    fn set_last_book(&self, space: SpaceId, class: ClassId, book: Sha256) -> Outcome<()> {
        self.database
            .connection()
            .execute(
                "INSERT INTO class_book (class_id, space_id, book_sha256) VALUES (?1, ?2, ?3) \
                 ON CONFLICT (class_id) DO UPDATE SET space_id = excluded.space_id, book_sha256 = excluded.book_sha256",
                [class.to_string(), space.to_string(), book.to_string()],
            )
            .map(drop)
            .map_err(translate)
    }

    fn remove_book(&self, space: SpaceId, book: Sha256, expected: Marks) -> Outcome<BookRemoval> {
        let key = [space.to_string(), book.to_string()];
        self.transaction(|transaction| {
            let held: bool = transaction
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM study_book WHERE space_id = ?1 AND book_sha256 = ?2)",
                    params_from_iter(&key),
                    |row| row.get(0),
                )
                .map_err(translate)?;
            if !held {
                return Err(BookRepositoryError::NotFound);
            }
            let now = transaction
                .query_row(
                    "SELECT count(*), count(note) FROM annotation WHERE space_id = ?1 AND book_sha256 = ?2",
                    params_from_iter(&key),
                    |row| {
                        Ok(Marks {
                            total: row.get::<_, i64>(0)?.try_into().map_err(|_| invalid(0))?,
                            notes: row.get::<_, i64>(1)?.try_into().map_err(|_| invalid(1))?,
                        })
                    },
                )
                .map_err(translate)?;
            if now != expected {
                return Ok(BookRemoval::Changed(now));
            }
            for sql in [
                "DELETE FROM annotation WHERE space_id = ?1 AND book_sha256 = ?2",
                "DELETE FROM study_book WHERE space_id = ?1 AND book_sha256 = ?2",
            ] {
                transaction.execute(sql, params_from_iter(&key)).map_err(translate)?;
            }
            Ok(BookRemoval::Removed)
        })
    }
}

fn hold(connection: &Connection, space: SpaceId, id: AnnotationId, class: ClassId) -> Outcome<()> {
    connection
        .execute(
            "INSERT INTO annotation_class (annotation_id, space_id, class_id) VALUES (?1, ?2, ?3) \
             ON CONFLICT (annotation_id) DO UPDATE SET class_id = excluded.class_id",
            [id.to_string(), space.to_string(), class.to_string()],
        )
        .map(drop)
        .map_err(translate)
}

fn find(connection: &Connection, space: SpaceId, book: Sha256) -> Outcome<Option<ShelfBook>> {
    let sql = format!("{SHELF} AND study.book_sha256 = ?2");
    let params = [space.to_string(), book.to_string()];
    Ok(select(connection, &sql, params, read_shelf)?.pop())
}

fn select<T>(
    connection: &Connection,
    sql: &str,
    params: impl Params,
    read: fn(&Row<'_>) -> rusqlite::Result<T>,
) -> Outcome<Vec<T>> {
    let mut statement = connection.prepare(sql).map_err(translate)?;
    let rows = statement.query_map(params, read).map_err(translate)?;
    rows.collect::<rusqlite::Result<_>>().map_err(translate)
}

fn translate(error: Error) -> BookRepositoryError {
    let code = match &error {
        Error::SqliteFailure(failure, _) => Some(failure.extended_code),
        _ => None,
    };
    match code {
        Some(ffi::SQLITE_CONSTRAINT_PRIMARYKEY | ffi::SQLITE_CONSTRAINT_UNIQUE) => BookRepositoryError::DuplicateId,
        Some(ffi::SQLITE_CONSTRAINT_FOREIGNKEY) => BookRepositoryError::NotFound,
        _ => BookRepositoryError::Storage(error.to_string()),
    }
}

fn revision(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn read_shelf(row: &Row<'_>) -> rusqlite::Result<ShelfBook> {
    let sha256: Sha256 = parsed(row, 0)?;
    let cover = match row.get::<_, Option<String>>(5)? {
        None => None,
        Some(_) => Some(Cover {
            sha256: parsed(row, 5)?,
            kind: CoverType::from_media_type(&row.get::<_, String>(6)?).ok_or_else(|| invalid(6))?,
        }),
    };
    let book = Book {
        sha256,
        size: u64::try_from(row.get::<_, i64>(1)?).map_err(|_| invalid(1))?,
        title: row.get::<_, Option<String>>(2)?.map(Text::new),
        authors: row.get::<_, String>(3)?.lines().map(Text::new).collect(),
        language: row.get(4)?,
        cover,
    };
    let position = match row.get::<_, Option<String>>(9)? {
        None => None,
        Some(_) => Some(parsed(row, 9)?),
    };
    let study = StudyBook {
        space: parsed(row, 7)?,
        book: sha256,
        fallback_title: Text::new(row.get::<_, String>(8)?),
        position,
        added_at: instant(row, 10)?,
    };
    Ok(ShelfBook { book, study })
}

fn mark_text(mark: Mark) -> (&'static str, Option<&'static str>) {
    match mark {
        Mark::Underline => ("underline", None),
        Mark::Bookmark => ("bookmark", None),
        Mark::Highlight(color) => {
            let color = match color {
                Color::Yellow => "yellow",
                Color::Green => "green",
                Color::Blue => "blue",
                Color::Pink => "pink",
            };
            ("highlight", Some(color))
        }
    }
}

fn read_mark(row: &Row<'_>) -> rusqlite::Result<Mark> {
    let kind: String = row.get(3)?;
    let color: Option<String> = row.get(4)?;
    match (kind.as_str(), color.as_deref()) {
        ("underline", None) => Ok(Mark::Underline),
        ("bookmark", None) => Ok(Mark::Bookmark),
        ("highlight", Some("yellow")) => Ok(Mark::Highlight(Color::Yellow)),
        ("highlight", Some("green")) => Ok(Mark::Highlight(Color::Green)),
        ("highlight", Some("blue")) => Ok(Mark::Highlight(Color::Blue)),
        ("highlight", Some("pink")) => Ok(Mark::Highlight(Color::Pink)),
        _ => Err(invalid(3)),
    }
}

fn read_annotation(row: &Row<'_>) -> rusqlite::Result<Annotation> {
    let text = |column| row.get::<_, String>(column);
    let anchor = Anchor::new(parsed(row, 5)?, &text(6)?, &text(7)?, &text(8)?, &text(9)?);
    Ok(Annotation {
        id: parsed(row, 0)?,
        space: parsed(row, 1)?,
        book: parsed(row, 2)?,
        mark: read_mark(row)?,
        anchor,
        note: row.get::<_, Option<String>>(10)?.map(Text::new),
        created_at: instant(row, 11)?,
        updated_at: instant(row, 12)?,
        revision: u64::try_from(row.get::<_, i64>(13)?).map_err(|_| invalid(13))?,
        class: row.get::<_, Option<String>>(14)?.map(|_| parsed(row, 14)).transpose()?,
    })
}
