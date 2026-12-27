use std::path::Path;

use kernel::Sha256;
use rusqlite::{Connection, OpenFlags};

use crate::{Database, OpenError};

type Kind = fn(String) -> Owner;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Contents {
    pub spaces: u64,
    pub notes: u64,
    pub books: u64,
    pub annotations: u64,
    pub cards: u64,
    pub reviews: u64,
}

// Reads a copy that is not in use, without migrating it.
pub fn contents(database: &Path) -> Result<Contents, OpenError> {
    crate::extension::register();
    let connection = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let count = |sql: &str| {
        let found = connection.query_row(sql, [], |row| row.get::<_, i64>(0));
        found.map(|found| u64::try_from(found).unwrap_or_default())
    };
    Ok(Contents {
        spaces: count("SELECT count(*) FROM space")?,
        notes: count("SELECT count(*) FROM note WHERE deleted_at IS NULL")?,
        books: count("SELECT count(DISTINCT book_sha256) FROM study_book")?,
        annotations: count("SELECT count(*) FROM annotation")?,
        cards: count("SELECT count(*) FROM card WHERE deleted_at IS NULL")?,
        reviews: count("SELECT count(*) FROM review_log")?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    Book(String),
    Cover(String),
    Note(String),
}

impl Database {
    // Names what cites each file, to tell the person what a damaged one affects.
    pub fn blob_owners(&self, hashes: &[Sha256]) -> Result<Vec<(Sha256, Owner)>, OpenError> {
        const BOOK: &str = "SELECT DISTINCT coalesce(book.title, study.fallback_title) FROM book \
                            JOIN study_book AS study ON study.book_sha256 = book.sha256 WHERE ";
        let connection = self.connection();
        let mut owners = Vec::new();
        for &hash in hashes {
            let kinds: [(String, Kind); 3] = [
                (format!("{BOOK} book.sha256 = ?1"), Owner::Book),
                (format!("{BOOK} book.cover_sha256 = ?1"), Owner::Cover),
                (
                    "SELECT DISTINCT note.title FROM note JOIN attachment ON attachment.note_id = note.id \
                     WHERE attachment.sha256 = ?1"
                        .to_owned(),
                    Owner::Note,
                ),
            ];
            for (sql, owner) in kinds {
                let mut statement = connection.prepare(&sql)?;
                let names = statement.query_map([hash.to_string()], |row| row.get::<_, String>(0))?;
                for name in names {
                    owners.push((hash, owner(name?)));
                }
            }
        }
        Ok(owners)
    }
}
