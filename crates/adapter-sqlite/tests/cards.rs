#![cfg(test)]

use std::path::PathBuf;
use std::time::Duration;

use adapter_sqlite::{Database, SqliteCards, SqliteSpaces};
use cards::{
    Card, CardContent, CardError, Cards, Entry, Interval, LogEntry, Ports, Rating, Scope, Studies, StudiesError,
    StudyState, UnitId,
};
use kernel::{Clock, SourceRef, SpaceId};
use reading::{Anchor, EpubInfo, Mark, NewMark, Reading, SpaceState, StudySpaces, StudySpacesError};
use rusqlite::{Connection, ErrorCode};
use spaces::{SpaceKind, SpaceRepository, Spaces};
use tempfile::TempDir;
use testkit::{FakeClasses, FakeClock, FakeInspector, FakeScheduler, InMemoryBlobs, SequentialIds};
use time::macros::{date, datetime, offset};

struct SqliteStudies(SqliteSpaces);

impl Studies for SqliteStudies {
    fn state(&self, space: SpaceId) -> Result<StudyState, StudiesError> {
        let found = self.0.find(space);
        let found = found.map_err(|error| StudiesError::Unavailable(error.to_string()))?;
        match found.ok_or(StudiesError::NotFound)? {
            space if space.kind == SpaceKind::Project => Ok(StudyState::NotStudy),
            space if space.archived => Ok(StudyState::ArchivedStudy),
            _ => Ok(StudyState::ActiveStudy),
        }
    }

    fn active_studies(&self) -> Result<Vec<SpaceId>, StudiesError> {
        let found = self.0.list();
        let found = found.map_err(|error| StudiesError::Unavailable(error.to_string()))?;
        Ok(found
            .into_iter()
            .filter(|space| space.kind == SpaceKind::Study && !space.archived)
            .map(|space| space.id)
            .collect())
    }
}

const STATE: &str = "SELECT group_concat(quote(card_id) || quote(face) || quote(stability) || quote(difficulty) \
                     || quote(due_at) || quote(due_day) || quote(last_review_at), ';') FROM card_state";

struct ReadingStudies(SqliteSpaces);

impl StudySpaces for ReadingStudies {
    fn state(&self, space: SpaceId) -> Result<SpaceState, StudySpacesError> {
        let found = self.0.find(space).map_err(|_| StudySpacesError::NotFound)?;
        match found.ok_or(StudySpacesError::NotFound)?.kind {
            SpaceKind::Study => Ok(SpaceState::ActiveStudy),
            SpaceKind::Project => Ok(SpaceState::NotStudy),
        }
    }
}

struct World {
    _dir: TempDir,
    path: PathBuf,
    clock: FakeClock,
    ids: SequentialIds,
}

struct App {
    studies: SqliteStudies,
    repository: SqliteCards,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("brain.db");
        Self {
            _dir: dir,
            path,
            clock: FakeClock::new(datetime!(2026-03-10 09:00:00.123456 -3), offset!(-3)),
            ids: SequentialIds::default(),
        }
    }

    fn open(&self) -> App {
        let database = Database::open(&self.path).expect("open");
        App {
            studies: SqliteStudies(database.spaces()),
            repository: database.cards(),
        }
    }

    fn cards<'a>(&'a self, app: &'a App) -> Cards<'a> {
        Cards::new(Ports {
            repository: &app.repository,
            studies: &app.studies,
            scheduler: &FakeScheduler,
            clock: &self.clock,
            ids: &self.ids,
        })
    }

    fn study(&self, app: &App, name: &str) -> SpaceId {
        let spaces = Spaces::new(&app.studies.0, &self.ids);
        spaces.create(SpaceKind::Study, name).expect("study").id
    }

    fn card(&self, app: &App, space: SpaceId, source: Option<SourceRef>) -> (Card, UnitId) {
        let content = CardContent::Basic {
            front: "pergunta".to_owned(),
            back: "resposta".to_owned(),
        };
        let card = self.cards(app).create(space, content, source).expect("card");
        let unit = card.units().next().expect("unit");
        (card, unit)
    }

    fn answer(&self, app: &App, space: SpaceId, unit: UnitId, rating: Rating) -> LogEntry {
        let shown = self.cards(app).present(space, unit).expect("present");
        let took = Duration::from_micros(4_321_987);
        self.cards(app).answer(&shown, rating, took).expect("answer")
    }

    fn raw(&self) -> Connection {
        let connection = Connection::open(&self.path).expect("raw");
        connection.pragma_update(None, "foreign_keys", true).expect("pragma");
        connection
    }
}

fn count(connection: &Connection, table: &str) -> i64 {
    let sql = format!("SELECT count(*) FROM {table}");
    connection.query_row(&sql, [], |row| row.get(0)).expect("count")
}

fn dump(connection: &Connection) -> String {
    connection
        .query_row(
            "SELECT group_concat(quote(id) || quote(position) || quote(card_id) || quote(space_id) || quote(face) \
             || quote(seq) || quote(kind) || quote(at) || quote(study_day) || quote(rating) || quote(response_ms) \
             || quote(interval_days) || quote(step_seconds) || quote(recall) || quote(model_id) || quote(undoes), \
             ';' ORDER BY position) FROM review_log",
            [],
            |row| row.get(0),
        )
        .expect("dump")
}

#[test]
fn registrar_uma_resposta() {
    let world = World::new();
    let app = world.open();
    let french = world.study(&app, "Francês");
    let (card, unit) = world.card(&app, french, None);
    world.answer(&app, french, unit, Rating::Good);
    world.clock.advance(time::Duration::days(9));

    let answered = world.answer(&app, french, unit, Rating::Hard);
    drop(app);

    let reopened = world.open();
    let history = world.cards(&reopened).history_of(french, unit).expect("history");
    assert_eq!(history.len(), 2);
    assert_eq!(history[1], answered);
    let Entry::Answer(answer) = &history[1].entry else {
        panic!("an answer");
    };
    assert_eq!(history[1].unit.card, card.id);
    assert_eq!(history[1].space, french);
    assert_eq!(history[1].at, datetime!(2026-03-19 09:00:00.123 -3));
    assert_eq!(history[1].study_day.date(), date!(2026 - 03 - 19));
    assert_eq!(answer.rating, Rating::Hard);
    assert_eq!(answer.response_time, Duration::from_millis(4321));
    let Entry::Answer(first) = &history[0].entry else {
        panic!("an answer");
    };
    assert_eq!(answer.previous, Some(first.interval));
    assert!(matches!(answer.interval, Interval::Days(_)));
    assert!(answer.recall.is_some_and(|recall| recall > 0.0 && recall < 1.0));
    assert_eq!(answer.model.as_str(), "falso/1");
    let state = world.cards(&reopened).state(french, unit).expect("state");
    assert_eq!(state.expect("scheduled").interval, answer.interval);
    assert_eq!(count(&world.raw(), "memory_model"), 1);
}

#[test]
fn editar_o_texto() {
    let world = World::new();
    let app = world.open();
    let french = world.study(&app, "Francês");
    let (card, unit) = world.card(&app, french, None);
    world.answer(&app, french, unit, Rating::Good);
    let state = world.cards(&app).state(french, unit).expect("state");
    let history = world.cards(&app).history_of(french, unit).expect("history");
    let corrected = CardContent::Basic {
        front: "pergunta corrigida".to_owned(),
        back: "resposta corrigida".to_owned(),
    };

    world
        .cards(&app)
        .edit(french, card.id, card.revision, corrected.clone())
        .expect("edit");
    drop(app);

    let reopened = world.open();
    let cards = world.cards(&reopened);
    assert_eq!(cards.card(french, card.id).expect("card").content, corrected);
    assert_eq!(cards.state(french, unit).expect("state"), state);
    assert_eq!(cards.history_of(french, unit).expect("history"), history);
    assert!(cards.queue(Scope::Study(french)).expect("queue").items.is_empty());
}

#[test]
fn a_origem_opcional_e_o_texto_sao_gravados() {
    let world = World::new();
    let app = world.open();
    let french = world.study(&app, "Francês");
    let note = "note:0190b8a4-7c2e-7f31-9a4b-000000000001".parse().expect("source");
    let (card, _) = world.card(&app, french, Some(note));

    let found = world.cards(&world.open()).card(french, card.id).expect("card");

    assert_eq!(found, card);
}

#[test]
fn falha_no_meio_nao_deixa_registro_nem_reagendamento() {
    let world = World::new();
    let app = world.open();
    let french = world.study(&app, "Francês");
    let (_, unit) = world.card(&app, french, None);
    let raw = world.raw();
    raw.execute_batch("CREATE TRIGGER falha BEFORE INSERT ON card_state BEGIN SELECT RAISE(ABORT, 'falha'); END")
        .expect("trigger");
    let shown = world.cards(&app).present(french, unit).expect("present");

    let failed = world.cards(&app).answer(&shown, Rating::Good, Duration::from_secs(1));

    assert!(matches!(failed, Err(CardError::Repository(_))), "{failed:?}");
    for table in ["review_log", "card_state", "memory_model"] {
        assert_eq!(count(&raw, table), 0, "{table}");
    }
    raw.execute_batch("DROP TRIGGER falha").expect("drop");
    world
        .cards(&app)
        .answer(&shown, Rating::Good, Duration::from_secs(1))
        .expect("retry");
    assert_eq!((count(&raw, "review_log"), count(&raw, "card_state")), (1, 1));
}

#[test]
fn dois_processos_respondendo_o_mesmo_card_geram_um_so_registro() {
    let world = World::new();
    let app = world.open();
    let french = world.study(&app, "Francês");
    let (_, unit) = world.card(&app, french, None);
    let other = world.open();
    let first = world.cards(&app).present(french, unit).expect("present");
    let second = world.cards(&other).present(french, unit).expect("present");
    let took = Duration::from_secs(1);

    world.cards(&app).answer(&first, Rating::Good, took).expect("answer");
    let repeated = world.cards(&app).answer(&first, Rating::Good, took);
    let concurrent = world.cards(&other).answer(&second, Rating::Again, took);

    assert_eq!(repeated.map(|_| ()), Err(CardError::Conflict));
    assert_eq!(concurrent.map(|_| ()), Err(CardError::Conflict));
    assert_eq!(count(&world.raw(), "review_log"), 1);
}

fn answered() -> (World, SpaceId, SpaceId, UnitId) {
    let world = World::new();
    let app = world.open();
    let french = world.study(&app, "Francês");
    let ml = world.study(&app, "ML");
    let (_, unit) = world.card(&app, french, None);
    world.answer(&app, french, unit, Rating::Good);
    world.cards(&app).undo(Scope::Study(french)).expect("undo");
    world.answer(&app, french, unit, Rating::Easy);
    (world, french, ml, unit)
}

fn refused(connection: &Connection, sql: &str) {
    let error = connection.execute_batch(sql).expect_err(sql);
    assert_eq!(
        error.sqlite_error_code(),
        Some(ErrorCode::ConstraintViolation),
        "{sql}: {error}"
    );
}

#[test]
fn o_review_log_nao_aceita_alteracao_nem_exclusao() {
    let (world, _, ml, unit) = answered();
    let raw = world.raw();
    let before = dump(&raw);
    let replace = |changes: &str| {
        format!(
            "CREATE TEMP TABLE copy AS SELECT * FROM review_log WHERE position = 2; \
             UPDATE copy SET {changes}; INSERT OR REPLACE INTO review_log SELECT * FROM copy;"
        )
    };
    let fresh = "'0190b8a4-7c2e-7f31-9a4b-0000000000aa'";

    refused(&raw, "UPDATE review_log SET rating = 'again'");
    refused(&raw, "UPDATE OR REPLACE review_log SET position = 1 WHERE position = 2");
    refused(&raw, "DELETE FROM review_log WHERE position = 1");
    refused(&raw, "DELETE FROM review_log");
    let conflicting = [
        "position = 99, seq = 99, undoes = NULL, kind = 'undo'".to_owned(),
        format!("id = {fresh}, seq = 99"),
        format!("id = {fresh}, position = 99"),
        format!("id = {fresh}, position = 99, seq = 99"),
    ];
    for changes in conflicting {
        let outcome = raw.execute_batch(&replace(&changes));
        assert!(outcome.is_err(), "{changes}");
        raw.execute_batch("DROP TABLE IF EXISTS temp.copy").expect("drop");
    }
    refused(&raw, &format!("DELETE FROM card WHERE id = '{}'", unit.card));
    refused(&raw, &format!("UPDATE card SET space_id = '{ml}'"));
    raw.execute_batch(&format!(
        "PRAGMA recursive_triggers = ON; INSERT OR REPLACE INTO card SELECT * FROM card WHERE id = '{}'",
        unit.card
    ))
    .expect("same card");
    refused(
        &raw,
        &format!(
            "INSERT OR REPLACE INTO card SELECT id, '{ml}', kind, front, back, source, suspended, created_at, \
             updated_at, deleted_at, revision FROM card"
        ),
    );
    refused(&raw, "DELETE FROM space");
    refused(&raw, "DELETE FROM memory_model");
    refused(&raw, "UPDATE memory_model SET parameters = '1'");
    refused(
        &raw,
        "INSERT OR REPLACE INTO memory_model SELECT id, algorithm, '1', created_at FROM memory_model",
    );

    assert_eq!(dump(&raw), before);
    assert_eq!(count(&raw, "review_log"), 3);
}

#[test]
fn excluir_o_card_guarda_o_historico() {
    let (world, french, _, unit) = answered();
    let app = world.open();
    let before = dump(&world.raw());
    let card = world.cards(&app).card(french, unit.card).expect("card");

    world
        .cards(&app)
        .delete(french, card.id, card.revision)
        .expect("delete");

    assert_eq!(dump(&world.raw()), before);
    assert_eq!(world.cards(&app).history_of(french, unit).expect("history").len(), 3);
}

#[test]
fn o_banco_recusa_card_fora_de_estudo_e_registro_cruzado() {
    let (world, french, ml, unit) = answered();
    let app = world.open();
    let project = Spaces::new(&app.studies.0, &world.ids)
        .create(SpaceKind::Project, "brain")
        .expect("project")
        .id;
    let raw = world.raw();
    let card = unit.card;
    let new_card = |space: SpaceId| {
        format!(
            "INSERT INTO card VALUES ('0190b8a4-7c2e-7f31-9a4b-0000000000ab', '{space}', 'basic', 'f', 'v', NULL, \
             0, 1, 1, NULL, 1)"
        )
    };
    let log = |space: SpaceId, kind: &str, undoes: &str, rating: &str| {
        format!(
            "INSERT INTO review_log SELECT '0190b8a4-7c2e-7f31-9a4b-0000000000ac', 50, '{card}', '{space}', \
             face, 50, '{kind}', at, study_day, {rating}, response_ms, previous_step_seconds, previous_days, \
             step_seconds, interval_days, recall, model_id, {undoes} FROM review_log WHERE position = 1"
        )
    };

    refused(&raw, &new_card(project));
    refused(&raw, &log(ml, "answer", "NULL", "rating"));
    refused(&raw, &log(french, "answer", "NULL", "NULL"));
    refused(&raw, &log(french, "undo", "NULL", "rating"));
    refused(
        &raw,
        &format!("UPDATE card_state SET space_id = '{ml}' WHERE card_id = '{card}'"),
    );
    refused(
        &raw,
        &format!("INSERT INTO study_option VALUES ('{project}', 0.9, 20, 600)"),
    );
    refused(
        &raw,
        &format!("INSERT INTO study_option VALUES ('{ml}', 0.97, 20, 600)"),
    );
    refused(
        &raw,
        &format!("INSERT INTO study_option VALUES ('{ml}', 0.9, 20, 86400)"),
    );
    raw.execute_batch(&new_card(ml)).expect("a study holds cards");
}

#[test]
fn o_relogio_de_teste_tem_precisao_maior_que_a_gravada() {
    let world = World::new();

    assert_ne!(world.clock.now_utc().nanosecond() % 1_000_000, 0);
}

#[test]
fn o_recalculo_pelo_historico_gravado_e_igual_ao_estado_gravado() {
    let (world, french, _, unit) = answered();
    let app = world.open();
    world.clock.advance(time::Duration::days(30));
    world.answer(&app, french, unit, Rating::Again);
    world.clock.advance(time::Duration::minutes(10));
    world.answer(&app, french, unit, Rating::Good);

    let history = world.cards(&app).history_of(french, unit).expect("history");
    let replayed = cards::replay(
        &FakeScheduler,
        &cards::Scheduler::default_model(&FakeScheduler),
        &history,
    );

    assert_eq!(
        replayed.expect("replay"),
        world.cards(&app).state(french, unit).expect("state")
    );
}

#[test]
fn cards_de_livro_removido() {
    let world = World::new();
    let app = world.open();
    let ml = world.study(&app, "ML");
    let database = Database::open(&world.path).expect("open");
    let books = database.books();
    let studies = ReadingStudies(database.spaces());
    let inspector = FakeInspector::default();
    inspector.knows(b"livro sintetico", Ok(EpubInfo::default()));
    let blobs = InMemoryBlobs::default();
    let classes = FakeClasses::default();
    let reading = Reading::new(reading::Ports {
        repository: &books,
        studies: &studies,
        classes: &classes,
        inspector: &inspector,
        blobs: &blobs,
        clock: &world.clock,
        ids: &world.ids,
    });
    let book = reading.add(ml, "a.epub", b"livro sintetico").expect("add").book.sha256;
    let anchor = Anchor::new("epubcfi(/6/4)".parse().expect("cfi"), "trecho", "", "", "Um");
    let new = NewMark {
        mark: Mark::Underline,
        anchor: &anchor,
        note: None,
        class: None,
    };
    reading.mark(ml, book, new).expect("mark");
    let source = SourceRef::EpubExcerpt {
        book,
        cfi: anchor.cfi().clone(),
    };
    let (card, unit) = world.card(&app, ml, Some(source.clone()));
    world.answer(&app, ml, unit, Rating::Good);
    let history = world.cards(&app).history_of(ml, unit).expect("history");
    let schedule = world
        .raw()
        .query_row(STATE, [], |row| row.get::<_, String>(0))
        .expect("state");
    let log = dump(&world.raw());
    assert!(reading.resolve(ml, &source).expect("resolve").is_some());

    let informed = reading.marks(ml, book).expect("marks");
    reading.remove_book(ml, book, informed).expect("remove");

    assert_eq!(reading.resolve(ml, &source), Ok(None));
    assert_eq!(world.cards(&app).card(ml, card.id), Ok(card));
    assert_eq!(world.cards(&app).history_of(ml, unit).expect("history"), history);
    assert_eq!(dump(&world.raw()), log);
    let kept = world
        .raw()
        .query_row(STATE, [], |row| row.get::<_, String>(0))
        .expect("state");
    assert_eq!(kept, schedule);
}
