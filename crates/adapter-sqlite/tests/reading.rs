#![cfg(test)]

use adapter_sqlite::{Database, SqliteSpaces};
use kernel::SpaceId;
use reading::{Anchor, EpubInfo, Mark, NewMark, Ports, Reading, SpaceState, StudySpaces, StudySpacesError};
use rusqlite::Connection;
use spaces::{SpaceKind, SpaceRepository, Spaces};
use testkit::{FakeClasses, FakeClock, FakeInspector, InMemoryBlobs, SequentialIds};
use time::UtcOffset;
use time::macros::datetime;

struct Studies(SqliteSpaces);

impl StudySpaces for Studies {
    fn state(&self, space: SpaceId) -> Result<SpaceState, StudySpacesError> {
        let found = self.0.find(space).map_err(|_| StudySpacesError::NotFound)?;
        match found.ok_or(StudySpacesError::NotFound)?.kind {
            SpaceKind::Study => Ok(SpaceState::ActiveStudy),
            SpaceKind::Project => Ok(SpaceState::NotStudy),
        }
    }
}

#[test]
fn mesmo_livro_em_dois_estudos_com_um_unico_arquivo_guardado() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("brain.db");
    let database = Database::open(&path).expect("open");
    let (spaces, books) = (database.spaces(), database.books());
    let ids = SequentialIds::default();
    let create = |name| {
        let created = Spaces::new(&spaces, &ids).create(SpaceKind::Study, name);
        created.expect("study").id
    };
    let (ml, stats) = (create("ML"), create("Estatística"));
    let studies = Studies(database.spaces());
    let inspector = FakeInspector::default();
    inspector.knows(b"livro sintetico", Ok(EpubInfo::default()));
    let blobs = InMemoryBlobs::default();
    let clock = FakeClock::new(datetime!(2026-03-10 01:30 UTC), UtcOffset::UTC);
    let classes = FakeClasses::default();
    let reading = Reading::new(Ports {
        repository: &books,
        studies: &studies,
        classes: &classes,
        inspector: &inspector,
        blobs: &blobs,
        clock: &clock,
        ids: &ids,
    });

    let first = reading.add(ml, "a.epub", b"livro sintetico").expect("ml");
    let second = reading.add(stats, "b.epub", b"livro sintetico").expect("stats");

    assert_eq!(first.book, second.book);
    assert_eq!(blobs.len(), 1);
    let raw = Connection::open(&path).expect("raw");
    let count = |table: &str| -> i64 {
        let sql = format!("SELECT count(*) FROM {table}");
        raw.query_row(&sql, [], |row| row.get(0)).expect("count")
    };
    assert_eq!((count("book"), count("study_book")), (1, 2));
    assert_eq!(
        reading.content(stats, second.book.sha256).expect("content"),
        b"livro sintetico"
    );
}

#[test]
fn a_remocao_do_livro_e_desfeita_inteira_quando_falha_no_meio() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("brain.db");
    let database = Database::open(&path).expect("open");
    let (spaces, books) = (database.spaces(), database.books());
    let ids = SequentialIds::default();
    let created = Spaces::new(&spaces, &ids).create(SpaceKind::Study, "ML");
    let ml = created.expect("study").id;
    let studies = Studies(database.spaces());
    let inspector = FakeInspector::default();
    inspector.knows(b"livro sintetico", Ok(EpubInfo::default()));
    let blobs = InMemoryBlobs::default();
    let clock = FakeClock::new(datetime!(2026-03-10 01:30 UTC), UtcOffset::UTC);
    let classes = FakeClasses::default();
    let reading = Reading::new(Ports {
        repository: &books,
        studies: &studies,
        classes: &classes,
        inspector: &inspector,
        blobs: &blobs,
        clock: &clock,
        ids: &ids,
    });
    let book = reading.add(ml, "a.epub", b"livro sintetico").expect("add").book.sha256;
    let anchor = Anchor::new("epubcfi(/6/4)".parse().expect("cfi"), "trecho", "", "", "Um");
    let new = NewMark {
        mark: Mark::Underline,
        anchor: &anchor,
        note: Some("nota"),
        class: None,
    };
    reading.mark(ml, book, new).expect("mark");
    let informed = reading.marks(ml, book).expect("marks");
    let raw = Connection::open(&path).expect("raw");
    let sabotage = "CREATE TRIGGER sabotage BEFORE DELETE ON study_book BEGIN SELECT RAISE(ABORT, 'x'); END";
    raw.execute(sabotage, []).expect("trigger");

    assert!(reading.remove_book(ml, book, informed).is_err());

    assert_eq!(reading.marks(ml, book), Ok(informed));
    assert_eq!(reading.shelf(ml).map(|shelf| shelf.len()), Ok(1));
}
