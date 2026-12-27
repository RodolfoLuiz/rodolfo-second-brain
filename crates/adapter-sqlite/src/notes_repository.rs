use std::collections::BTreeMap;

use kernel::{NoteId, Sha256, SourceRef, SpaceId, TemplateId};
use notes::{
    Attachment, Author, Citation, ImageType, LinkTarget, Note, NoteChange, NoteRepository, NoteRepositoryError,
    NoteSummary, NoteTemplate, StoredLink, Tag, Text, Title,
};
use rusqlite::{Connection, Error, OptionalExtension, Params, Row, Transaction, TransactionBehavior, ffi, params};
use time::OffsetDateTime;

use crate::Database;
use crate::brain_repository::drop_source;

const NOTE: &str = "id, space_id, title, body, author, edited_by_user, created_at, updated_at, deleted_at, revision";
const ATTACHMENT: &str = "id, space_id, note_id, sha256, media_type, file_name, created_at";
const NANOS_PER_MILLI: i128 = 1_000_000;

type Outcome<T> = Result<T, NoteRepositoryError>;

#[derive(Debug, Clone)]
pub struct SqliteNotes {
    database: Database,
}

impl SqliteNotes {
    pub(crate) fn new(database: Database) -> Self {
        Self { database }
    }

    fn transaction(&self, work: impl FnOnce(&Transaction<'_>) -> Outcome<()>) -> Outcome<()> {
        let mut connection = self.database.connection();
        // Taking the write lock up front lets the busy timeout apply instead of failing on upgrade.
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(translate)?;
        work(&transaction)?;
        transaction.commit().map_err(translate)
    }

    fn select<T>(
        &self,
        sql: &str,
        params: impl Params,
        read: fn(&Row<'_>) -> rusqlite::Result<Outcome<T>>,
    ) -> Outcome<Vec<T>> {
        select(&self.database.connection(), sql, params, read)
    }

    fn notes(&self, filter: &str, key: String) -> Outcome<Vec<Note>> {
        let connection = self.database.connection();
        let sql = format!("SELECT {NOTE} FROM note WHERE {filter} = ?1 ORDER BY id");
        let mut notes = select(&connection, &sql, [&key], read_note)?;
        let sql = format!(
            "SELECT note_id, tag FROM note_tag WHERE note_id IN (SELECT id FROM note WHERE {filter} = ?1) \
             ORDER BY note_id, tag_key"
        );
        let mut tags: BTreeMap<NoteId, Vec<Tag>> = BTreeMap::new();
        for (note, tag) in select(&connection, &sql, [&key], read_tag)? {
            tags.entry(note).or_default().push(tag);
        }
        for note in &mut notes {
            note.tags = tags.remove(&note.id).unwrap_or_default();
        }
        Ok(notes)
    }
}

impl NoteRepository for SqliteNotes {
    fn insert(&self, change: NoteChange<'_>) -> Outcome<()> {
        self.transaction(|transaction| {
            let note = change.note;
            let sql = format!("INSERT INTO note ({NOTE}, title_key) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)");
            transaction
                .execute(
                    &sql,
                    params![
                        note.id.to_string(),
                        note.space.to_string(),
                        note.title.as_str(),
                        note.body.as_str(),
                        author_text(note.author),
                        note.edited_by_user,
                        millis(note.created_at),
                        millis(note.updated_at),
                        note.deleted_at.map(millis),
                        revision(note.revision),
                        note.title.key(),
                    ],
                )
                .map_err(duplicate)?;
            write_parts(transaction, change)
        })
    }

    fn update(&self, change: NoteChange<'_>, expected: u64) -> Outcome<()> {
        self.transaction(|transaction| {
            let note = change.note;
            let changed = transaction
                .execute(
                    "UPDATE note SET title = ?3, title_key = ?4, body = ?5, author = ?6, edited_by_user = ?7, \
                     updated_at = ?8, deleted_at = ?9, revision = ?10 WHERE id = ?1 AND revision = ?2",
                    params![
                        note.id.to_string(),
                        revision(expected),
                        note.title.as_str(),
                        note.title.key(),
                        note.body.as_str(),
                        author_text(note.author),
                        note.edited_by_user,
                        millis(note.updated_at),
                        note.deleted_at.map(millis),
                        revision(note.revision),
                    ],
                )
                .map_err(translate)?;
            if changed == 0 {
                let exists: bool = transaction
                    .query_row(
                        "SELECT EXISTS (SELECT 1 FROM note WHERE id = ?1)",
                        [note.id.to_string()],
                        |row| row.get(0),
                    )
                    .map_err(translate)?;
                return Err(if exists {
                    NoteRepositoryError::Conflict
                } else {
                    NoteRepositoryError::NotFound
                });
            }
            write_parts(transaction, change)
        })
    }

    fn find(&self, id: NoteId) -> Outcome<Option<Note>> {
        Ok(self.notes("id", id.to_string())?.pop())
    }

    fn in_space(&self, space: SpaceId) -> Outcome<Vec<Note>> {
        self.notes("space_id", space.to_string())
    }

    fn links(&self, id: NoteId) -> Outcome<Vec<StoredLink>> {
        read_links(&self.database.connection(), id)
    }

    fn titled(&self, spaces: &[SpaceId], key: &str) -> Outcome<Vec<NoteSummary>> {
        let connection = self.database.connection();
        let mut found = Vec::new();
        for space in spaces {
            let sql = "SELECT id, space_id, title FROM note \
                       WHERE space_id = ?1 AND title_key = ?2 AND deleted_at IS NULL";
            found.extend(select(&connection, sql, params![space.to_string(), key], read_summary)?);
        }
        found.sort_by_key(|note| note.id);
        Ok(found)
    }

    fn citations(&self, spaces: &[SpaceId], target: NoteId, key: &str) -> Outcome<Vec<Citation>> {
        let connection = self.database.connection();
        let mut found = Vec::new();
        for space in spaces {
            let sql = "SELECT note.id, note.space_id, note.title, note.deleted_at IS NOT NULL, \
                       link.target_title, link.target_note_id, link.target_space_id \
                       FROM note_link AS link JOIN note ON note.id = link.source_note_id \
                       WHERE link.space_id = ?1 AND (link.target_title_key = ?2 OR link.target_note_id = ?3) \
                       ORDER BY note.id, link.target_title_key";
            let params = params![space.to_string(), key, target.to_string()];
            found.extend(select(&connection, sql, params, read_citation)?);
        }
        Ok(found)
    }

    fn trashed_until(&self, cutoff: OffsetDateTime) -> Outcome<Vec<NoteSummary>> {
        let sql = "SELECT id, space_id, title FROM note WHERE deleted_at <= ?1 ORDER BY id";
        self.select(sql, [millis(cutoff)], read_summary)
    }

    // Its excerpts leave the brain in the same transaction, without waiting for a Sync.
    fn purge(&self, id: NoteId, cutoff: OffsetDateTime) -> Outcome<bool> {
        let mut purged = false;
        self.transaction(|transaction| {
            let sql = "SELECT space_id FROM note WHERE id = ?1 AND deleted_at <= ?2";
            let space: Option<String> = transaction
                .query_row(sql, params![id.to_string(), millis(cutoff)], |row| row.get(0))
                .optional()
                .map_err(translate)?;
            let Some(space) = space else { return Ok(()) };
            let space = space
                .parse()
                .map_err(|_| NoteRepositoryError::Storage("space_id".to_owned()))?;
            drop_source(transaction, space, &SourceRef::note(id)).map_err(translate)?;
            transaction
                .execute("DELETE FROM note WHERE id = ?1", [id.to_string()])
                .map_err(translate)?;
            purged = true;
            Ok(())
        })?;
        Ok(purged)
    }

    fn add_attachment(&self, attachment: &Attachment) -> Outcome<Attachment> {
        let mut stored = None;
        self.transaction(|transaction| {
            insert_attachment(transaction, attachment)?;
            let sql = format!("SELECT {ATTACHMENT} FROM attachment WHERE note_id = ?1 AND sha256 = ?2");
            let params = [attachment.note.to_string(), attachment.sha256.to_string()];
            stored = select(transaction, &sql, params, read_attachment)?.pop();
            Ok(())
        })?;
        stored.ok_or(NoteRepositoryError::NotFound)
    }

    fn attachments(&self, note: NoteId) -> Outcome<Vec<Attachment>> {
        let sql = format!("SELECT {ATTACHMENT} FROM attachment WHERE note_id = ?1 ORDER BY id");
        self.select(&sql, [note.to_string()], read_attachment)
    }

    fn attachment_in_space(&self, space: SpaceId, hash: Sha256) -> Outcome<Option<Attachment>> {
        let sql =
            format!("SELECT {ATTACHMENT} FROM attachment WHERE space_id = ?1 AND sha256 = ?2 ORDER BY id LIMIT 1");
        let params = [space.to_string(), hash.to_string()];
        Ok(self.select(&sql, params, read_attachment)?.pop())
    }

    fn insert_template(&self, template: &NoteTemplate) -> Outcome<()> {
        self.database
            .connection()
            .execute(
                "INSERT INTO note_template (id, space_id, name, name_key, body) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    template.id.to_string(),
                    template.space.to_string(),
                    template.name.as_str(),
                    template.name.key(),
                    template.body.as_str()
                ],
            )
            .map_err(|error| match code(&error) {
                Some(ffi::SQLITE_CONSTRAINT_UNIQUE) => NoteRepositoryError::NameTaken,
                _ => translate(error),
            })?;
        Ok(())
    }

    fn templates(&self, space: SpaceId) -> Outcome<Vec<NoteTemplate>> {
        let sql = "SELECT id, space_id, name, body FROM note_template WHERE space_id = ?1 ORDER BY id";
        self.select(sql, [space.to_string()], read_template)
    }

    fn delete_template(&self, space: SpaceId, id: TemplateId) -> Outcome<()> {
        let deleted = self.database.connection().execute(
            "DELETE FROM note_template WHERE space_id = ?1 AND id = ?2",
            [space.to_string(), id.to_string()],
        );
        match deleted.map_err(translate)? {
            0 => Err(NoteRepositoryError::NotFound),
            _ => Ok(()),
        }
    }
}

fn write_parts(transaction: &Transaction<'_>, change: NoteChange<'_>) -> Outcome<()> {
    let note = change.note;
    let (id, space) = (note.id.to_string(), note.space.to_string());
    transaction
        .execute("DELETE FROM note_tag WHERE note_id = ?1", [&id])
        .map_err(translate)?;
    for tag in &note.tags {
        transaction
            .execute(
                "INSERT INTO note_tag (note_id, space_id, tag, tag_key) VALUES (?1, ?2, ?3, ?4)",
                params![id, space, tag.as_str(), tag.key()],
            )
            .map_err(translate)?;
    }
    write_links(transaction, note, change.links)?;
    for binding in change.bindings {
        set_target(transaction, binding.source, binding.title.key(), binding.target)?;
    }
    for attachment in change.attachments {
        insert_attachment(transaction, attachment)?;
    }
    Ok(())
}

// Unchanged rows are not rewritten: one bound to a space unlinked since then would be refused.
fn write_links(transaction: &Transaction<'_>, note: &Note, links: &[StoredLink]) -> Outcome<()> {
    let mut previous: BTreeMap<String, Option<LinkTarget>> = read_links(transaction, note.id)?
        .into_iter()
        .map(|link| (link.title.key().to_owned(), link.target))
        .collect();
    for link in links {
        let key = link.title.key();
        match previous.remove(key) {
            Some(known) => {
                if let Some(target) = link.target.filter(|_| known != link.target) {
                    set_target(transaction, note.id, key, target)?;
                }
            }
            None => {
                transaction
                    .execute(
                        "INSERT INTO note_link (source_note_id, space_id, target_title, target_title_key, \
                         target_note_id, target_space_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![
                            note.id.to_string(),
                            note.space.to_string(),
                            link.title.as_str(),
                            key,
                            link.target.map(|target| target.note.to_string()),
                            link.target.map(|target| target.space.to_string()),
                        ],
                    )
                    .map_err(translate)?;
            }
        }
    }
    for key in previous.keys() {
        transaction
            .execute(
                "DELETE FROM note_link WHERE source_note_id = ?1 AND target_title_key = ?2",
                params![note.id.to_string(), key],
            )
            .map_err(translate)?;
    }
    Ok(())
}

fn set_target(transaction: &Transaction<'_>, source: NoteId, key: &str, target: LinkTarget) -> Outcome<()> {
    transaction
        .execute(
            "UPDATE note_link SET target_note_id = ?3, target_space_id = ?4 \
             WHERE source_note_id = ?1 AND target_title_key = ?2",
            params![
                source.to_string(),
                key,
                target.note.to_string(),
                target.space.to_string()
            ],
        )
        .map_err(translate)?;
    Ok(())
}

fn insert_attachment(transaction: &Transaction<'_>, attachment: &Attachment) -> Outcome<()> {
    let sql = format!(
        "INSERT INTO attachment ({ATTACHMENT}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT (note_id, sha256) DO NOTHING"
    );
    transaction
        .execute(
            &sql,
            params![
                attachment.id.to_string(),
                attachment.space.to_string(),
                attachment.note.to_string(),
                attachment.sha256.to_string(),
                attachment.media_type.media_type(),
                attachment.file_name.as_str(),
                millis(attachment.created_at),
            ],
        )
        .map_err(translate)?;
    Ok(())
}

fn select<T>(
    connection: &Connection,
    sql: &str,
    params: impl Params,
    read: fn(&Row<'_>) -> rusqlite::Result<Outcome<T>>,
) -> Outcome<Vec<T>> {
    let mut statement = connection.prepare(sql).map_err(translate)?;
    let rows = statement.query_map(params, read).map_err(translate)?;
    rows.map(|row| row.map_err(translate)?).collect()
}

fn read_links(connection: &Connection, id: NoteId) -> Outcome<Vec<StoredLink>> {
    let sql = "SELECT target_title, target_note_id, target_space_id FROM note_link \
               WHERE source_note_id = ?1 ORDER BY target_title_key";
    select(connection, sql, [id.to_string()], |row| link_at(row, 0))
}

fn link_at(row: &Row<'_>, first: usize) -> rusqlite::Result<Outcome<StoredLink>> {
    let title: String = row.get(first)?;
    let note: Option<String> = row.get(first + 1)?;
    let space: Option<String> = row.get(first + 2)?;
    Ok(decode_link(&title, note.zip(space)))
}

fn decode_link(title: &str, target: Option<(String, String)>) -> Outcome<StoredLink> {
    let target = target
        .map(|(note, space)| {
            Ok::<_, NoteRepositoryError>(LinkTarget {
                note: note.parse().map_err(|_| corrupt(&note))?,
                space: space.parse().map_err(|_| corrupt(&note))?,
            })
        })
        .transpose()?;
    Ok(StoredLink {
        title: Title::new(title).map_err(|_| corrupt("ligação"))?,
        target,
    })
}

fn read_note(row: &Row<'_>) -> rusqlite::Result<Outcome<Note>> {
    let id: String = row.get(0)?;
    let space: String = row.get(1)?;
    let title: String = row.get(2)?;
    let body: String = row.get(3)?;
    let author: String = row.get(4)?;
    let edited_by_user = row.get(5)?;
    let created_at: i64 = row.get(6)?;
    let updated_at: i64 = row.get(7)?;
    let deleted_at: Option<i64> = row.get(8)?;
    let revision: i64 = row.get(9)?;
    let decode = || {
        Some(Note {
            id: id.parse().ok()?,
            space: space.parse().ok()?,
            title: Title::new(&title).ok()?,
            body: Text::new(body),
            tags: Vec::new(),
            author: match author.as_str() {
                "user" => Author::User,
                "tool" => Author::Tool,
                _ => return None,
            },
            edited_by_user,
            created_at: instant(created_at)?,
            updated_at: instant(updated_at)?,
            deleted_at: match deleted_at {
                Some(at) => Some(instant(at)?),
                None => None,
            },
            revision: u64::try_from(revision).ok()?,
        })
    };
    Ok(decode().ok_or_else(|| corrupt(&id)))
}

fn read_tag(row: &Row<'_>) -> rusqlite::Result<Outcome<(NoteId, Tag)>> {
    let id: String = row.get(0)?;
    let tag: String = row.get(1)?;
    let decoded = id.parse().ok().zip(Tag::new(&tag).ok());
    Ok(decoded.ok_or_else(|| corrupt(&id)))
}

fn read_summary(row: &Row<'_>) -> rusqlite::Result<Outcome<NoteSummary>> {
    let id: String = row.get(0)?;
    let space: String = row.get(1)?;
    let title: String = row.get(2)?;
    let decode = || {
        Some(NoteSummary {
            id: id.parse().ok()?,
            space: space.parse().ok()?,
            title: Title::new(&title).ok()?,
        })
    };
    Ok(decode().ok_or_else(|| corrupt(&id)))
}

fn read_citation(row: &Row<'_>) -> rusqlite::Result<Outcome<Citation>> {
    let source = read_summary(row)?;
    let trashed = row.get(3)?;
    let link = link_at(row, 4)?;
    Ok(source.and_then(|source| {
        Ok(Citation {
            source,
            trashed,
            link: link?,
        })
    }))
}

fn read_attachment(row: &Row<'_>) -> rusqlite::Result<Outcome<Attachment>> {
    let id: String = row.get(0)?;
    let space: String = row.get(1)?;
    let note: String = row.get(2)?;
    let hash: String = row.get(3)?;
    let media_type: String = row.get(4)?;
    let file_name: String = row.get(5)?;
    let created_at: i64 = row.get(6)?;
    let decode = || {
        Some(Attachment {
            id: id.parse().ok()?,
            space: space.parse().ok()?,
            note: note.parse().ok()?,
            sha256: hash.parse().ok()?,
            media_type: ImageType::from_media_type(&media_type)?,
            file_name: Text::new(file_name),
            created_at: instant(created_at)?,
        })
    };
    Ok(decode().ok_or_else(|| corrupt(&id)))
}

fn read_template(row: &Row<'_>) -> rusqlite::Result<Outcome<NoteTemplate>> {
    let id: String = row.get(0)?;
    let space: String = row.get(1)?;
    let name: String = row.get(2)?;
    let body: String = row.get(3)?;
    let decode = || {
        Some(NoteTemplate {
            id: id.parse().ok()?,
            space: space.parse().ok()?,
            name: Title::new(&name).ok()?,
            body: Text::new(body),
        })
    };
    Ok(decode().ok_or_else(|| corrupt(&id)))
}

fn author_text(author: Author) -> &'static str {
    match author {
        Author::User => "user",
        Author::Tool => "tool",
    }
}

fn millis(at: OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos().div_euclid(NANOS_PER_MILLI)).unwrap_or(i64::MAX)
}

fn instant(millis: i64) -> Option<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(millis) * NANOS_PER_MILLI).ok()
}

fn revision(revision: u64) -> i64 {
    i64::try_from(revision).unwrap_or(i64::MAX)
}

fn corrupt(id: &str) -> NoteRepositoryError {
    NoteRepositoryError::Storage(format!("registro inválido: {id}"))
}

fn code(error: &Error) -> Option<i32> {
    error.sqlite_error().map(|failure| failure.extended_code)
}

fn duplicate(error: Error) -> NoteRepositoryError {
    match code(&error) {
        Some(ffi::SQLITE_CONSTRAINT_UNIQUE) => NoteRepositoryError::DuplicateId,
        _ => translate(error),
    }
}

fn translate(error: Error) -> NoteRepositoryError {
    match code(&error) {
        Some(ffi::SQLITE_CONSTRAINT_PRIMARYKEY) => NoteRepositoryError::DuplicateId,
        Some(ffi::SQLITE_CONSTRAINT_FOREIGNKEY) => NoteRepositoryError::NotFound,
        _ => NoteRepositoryError::Storage(error.to_string()),
    }
}
