use std::path::Path;

use kernel::Sha256;
use rusqlite::{Connection, OpenFlags};

use crate::{Database, OpenError};

type Kind = fn(String) -> Owner;
type Held = fn(String, String) -> Owner;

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
    Card { study: String, summary: String },
    Draft { study: String, summary: String },
}

const SUMMARY_CHARS: usize = 40;

fn summary(front: &str) -> String {
    let mut text = String::new();
    let mut rest = front;
    while let Some(at) = rest.find("![") {
        let Some(end) = rest[at..].find(')') else { break };
        text.push_str(&rest[..at]);
        text.push(' ');
        rest = &rest[at + end + 1..];
    }
    text.push_str(rest);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return "sem texto".to_owned();
    }
    match text.char_indices().nth(SUMMARY_CHARS) {
        Some((cut, _)) => format!("{}…", text[..cut].trim_end()),
        None => text,
    }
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
            let held: [(&str, Held); 2] = [
                (
                    "SELECT space.name, card.front FROM card_image AS held JOIN card ON card.id = held.card_id \
                     JOIN space ON space.id = held.space_id WHERE held.sha256 = ?1 ORDER BY card.id",
                    |study, summary| Owner::Card { study, summary },
                ),
                (
                    "SELECT space.name, draft.front FROM draft_image AS held \
                     JOIN card_draft AS draft ON draft.id = held.draft_id \
                     JOIN space ON space.id = held.space_id WHERE held.sha256 = ?1 ORDER BY draft.id",
                    |study, summary| Owner::Draft { study, summary },
                ),
            ];
            for (sql, owner) in held {
                let mut statement = connection.prepare(sql)?;
                let found = statement.query_map([hash.to_string()], |row| {
                    Ok(owner(row.get(0)?, summary(&row.get::<_, String>(1)?)))
                })?;
                for one in found {
                    owners.push((hash, one?));
                }
            }
        }
        Ok(owners)
    }
}
