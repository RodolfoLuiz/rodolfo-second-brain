use cards::{
    Card, CardContent, CardDraft, DraftInbox, DraftRecord, DraftRepository, DraftRepositoryError, DraftState, Shelf,
    Ticket,
};
use kernel::{DraftId, Sha256, SpaceId};
use rusqlite::{Connection, Error, Params, Row, TransactionBehavior, ffi, params};

use crate::Database;
use crate::cards_repository::{self, content_columns, insert_card, read_content};
use crate::values::{instant, invalid, millis, parsed};

const DRAFT: &str = "id, space_id, state, kind, front, back, proposed_kind, proposed_front, proposed_back, source, \
                     content_sha256, run_id, item_id, attempt, card_id, created_at, updated_at, revision";
const VISIBLE: &str = "(item_id IS NULL OR EXISTS (SELECT 1 FROM job WHERE job.item_id = card_draft.item_id \
                       AND job.kind = 'cards' AND job.state = 'done'))";

type Outcome<T> = Result<T, DraftRepositoryError>;

#[derive(Debug, Clone)]
pub struct SqliteDrafts {
    database: Database,
}

impl SqliteDrafts {
    pub(crate) fn new(database: Database) -> Self {
        Self { database }
    }

    fn update(connection: &Connection, draft: &CardDraft, expected: u64) -> Outcome<()> {
        let record = draft.record();
        let (kind, front, back) = content_columns(&record.content);
        let changed = connection
            .execute(
                "UPDATE card_draft SET state = ?4, kind = ?5, front = ?6, back = ?7, card_id = ?8, updated_at = ?9, \
                 revision = ?10 WHERE id = ?1 AND space_id = ?2 AND revision = ?3 AND state IN ('proposed', 'edited')",
                params![
                    record.id.to_string(),
                    record.space.to_string(),
                    integer(expected),
                    state_text(record.state),
                    kind,
                    front,
                    back,
                    record.card.map(|card| card.to_string()),
                    millis(record.updated_at),
                    integer(record.revision),
                ],
            )
            .map_err(translate)?;
        if changed > 0 {
            return Ok(());
        }
        let known = connection
            .prepare("SELECT 1 FROM card_draft WHERE id = ?1 AND space_id = ?2")
            .and_then(|mut found| found.exists([record.id.to_string(), record.space.to_string()]))
            .map_err(translate)?;
        Err(if known {
            DraftRepositoryError::Conflict
        } else {
            DraftRepositoryError::NotFound
        })
    }
}

impl DraftInbox for SqliteDrafts {
    fn shelf(&self, space: SpaceId) -> Outcome<Shelf> {
        let mut connection = self.database.connection();
        let transaction = connection.transaction().map_err(translate)?;
        shelf(&transaction, space).map_err(translate)
    }

    fn add(&self, space: SpaceId, decide: &mut dyn FnMut(&Shelf) -> Vec<CardDraft>) -> Outcome<()> {
        let mut connection = self.database.connection();
        // Taking the write lock up front makes the shelf and the insert one step for every process.
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(translate)?;
        let new = decide(&shelf(&transaction, space).map_err(translate)?);
        insert(&transaction, space, &new)?;
        transaction.commit().map_err(translate)
    }
}

impl DraftRepository for SqliteDrafts {
    fn find(&self, space: SpaceId, id: DraftId) -> Outcome<Option<CardDraft>> {
        let sql = format!("SELECT {DRAFT} FROM card_draft WHERE space_id = ?1 AND id = ?2 AND {VISIBLE}");
        let connection = self.database.connection();
        let found = query(&connection, &sql, [space.to_string(), id.to_string()]);
        Ok(found.map_err(translate)?.pop())
    }

    fn drafts(&self, space: SpaceId) -> Outcome<Vec<CardDraft>> {
        let sql = format!("SELECT {DRAFT} FROM card_draft WHERE space_id = ?1 AND {VISIBLE} ORDER BY created_at, id");
        query(&self.database.connection(), &sql, [space.to_string()]).map_err(translate)
    }

    fn save(&self, draft: &CardDraft, expected: u64) -> Outcome<()> {
        Self::update(&self.database.connection(), draft, expected)
    }

    fn approve(&self, draft: &CardDraft, expected: u64, card: &Card) -> Outcome<()> {
        let mut connection = self.database.connection();
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(translate)?;
        insert_card(&transaction, card).map_err(translate)?;
        Self::update(&transaction, draft, expected)?;
        transaction.commit().map_err(translate)
    }
}

pub(crate) fn shelf(connection: &Connection, space: SpaceId) -> rusqlite::Result<Shelf> {
    let drafts = format!("SELECT {DRAFT} FROM card_draft WHERE space_id = ?1 ORDER BY created_at, id");
    Ok(Shelf {
        cards: cards_repository::live_cards(connection, space)?,
        drafts: query(connection, &drafts, [space.to_string()])?,
    })
}

pub(crate) fn insert(connection: &Connection, space: SpaceId, drafts: &[CardDraft]) -> Outcome<()> {
    let sql = format!(
        "INSERT INTO card_draft ({DRAFT}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)"
    );
    let mut statement = connection.prepare(&sql).map_err(translate)?;
    for draft in drafts {
        let record = draft.record();
        if record.space != space || record.state != DraftState::Proposed {
            return Err(DraftRepositoryError::Conflict);
        }
        let (kind, front, back) = content_columns(&record.content);
        let (proposed_kind, proposed_front, proposed_back) = content_columns(&record.proposed);
        statement
            .execute(params![
                record.id.to_string(),
                record.space.to_string(),
                state_text(record.state),
                kind,
                front,
                back,
                proposed_kind,
                proposed_front,
                proposed_back,
                record.source.to_string(),
                record.excerpt.map(|hash| hash.to_string()),
                record.ticket.map(|ticket| ticket.run.to_string()),
                record.ticket.map(|ticket| ticket.item.to_string()),
                record.ticket.map(|ticket| ticket.attempt),
                record.card.map(|card| card.to_string()),
                millis(record.created_at),
                millis(record.updated_at),
                integer(record.revision),
            ])
            .map_err(translate)?;
    }
    Ok(())
}

fn query(connection: &Connection, sql: &str, params: impl Params) -> rusqlite::Result<Vec<CardDraft>> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map(params, read_draft)?;
    rows.collect()
}

fn read_draft(row: &Row<'_>) -> rusqlite::Result<CardDraft> {
    let ticket = match row.get::<_, Option<u32>>(13)? {
        None => None,
        Some(attempt) => Some(Ticket {
            run: parsed(row, 11)?,
            item: parsed(row, 12)?,
            attempt,
        }),
    };
    let excerpt: Option<Sha256> = match row.get::<_, Option<String>>(10)? {
        None => None,
        Some(_) => Some(parsed(row, 10)?),
    };
    let card = match row.get::<_, Option<String>>(14)? {
        None => None,
        Some(_) => Some(parsed(row, 14)?),
    };
    let content: CardContent = read_content(row, 3)?;
    Ok(CardDraft::restore(DraftRecord {
        id: parsed(row, 0)?,
        space: parsed(row, 1)?,
        state: read_state(row, 2)?,
        content,
        proposed: read_content(row, 6)?,
        source: parsed(row, 9)?,
        excerpt,
        ticket,
        card,
        created_at: instant(row, 15)?,
        updated_at: instant(row, 16)?,
        revision: u64::try_from(row.get::<_, i64>(17)?).map_err(|_| invalid(17))?,
    }))
}

fn state_text(state: DraftState) -> &'static str {
    match state {
        DraftState::Proposed => "proposed",
        DraftState::Edited => "edited",
        DraftState::Approved => "approved",
        DraftState::Discarded => "discarded",
    }
}

fn read_state(row: &Row<'_>, column: usize) -> rusqlite::Result<DraftState> {
    let text: String = row.get(column)?;
    [
        DraftState::Proposed,
        DraftState::Edited,
        DraftState::Approved,
        DraftState::Discarded,
    ]
    .into_iter()
    .find(|state| state_text(*state) == text)
    .ok_or_else(|| invalid(column))
}

fn integer(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn translate(error: Error) -> DraftRepositoryError {
    let failure = match &error {
        Error::SqliteFailure(failure, message) => Some((failure.extended_code, message.as_deref())),
        _ => None,
    };
    match failure {
        Some((ffi::SQLITE_CONSTRAINT_PRIMARYKEY | ffi::SQLITE_CONSTRAINT_UNIQUE, _)) => {
            DraftRepositoryError::DuplicateId
        }
        Some((_, Some("stale draft ticket"))) => DraftRepositoryError::StaleTicket,
        Some((_, Some("a new draft is only proposed"))) => DraftRepositoryError::DuplicateId,
        _ => DraftRepositoryError::Storage(error.to_string()),
    }
}
