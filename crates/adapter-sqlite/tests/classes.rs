#![cfg(test)]

use adapter_sqlite::Database;
use classes::{ClassEvent, ClassNote, ClassRepository, ClassRepositoryError, ClassRule, EventKey};
use kernel::{AnnotationId, ClassId, IdGenerator, NoteId, Sha256, SpaceId};
use reading::{Anchor, Annotation, Book, BookRepository, BookRepositoryError, Mark, StudyBook, Text};
use rusqlite::Connection;
use tempfile::TempDir;
use testkit::{SequentialIds, contract};
use time::macros::datetime;

struct World {
    database: Database,
    raw: Connection,
    ids: SequentialIds,
    dir: TempDir,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let database = Database::open(&dir.path().join("brain.db")).expect("open");
        let raw = Connection::open(dir.path().join("brain.db")).expect("raw");
        raw.pragma_update(None, "foreign_keys", true).expect("pragma");
        Self {
            dir,
            database,
            raw,
            ids: SequentialIds::default(),
        }
    }

    fn space(&self, kind: &str) -> SpaceId {
        let id = SpaceId::from(self.ids.next_id());
        let sql = format!("INSERT INTO space VALUES ('{id}', '{kind}', '{id}', '{id}', 0)");
        self.raw.execute_batch(&sql).expect("space");
        id
    }

    fn note(&self, space: SpaceId) -> NoteId {
        let id = NoteId::from(self.ids.next_id());
        let sql = format!("INSERT INTO note VALUES ('{id}', '{space}', 't', 't', '', 'user', 0, 1, 1, NULL, 1)");
        self.raw.execute_batch(&sql).expect("note");
        id
    }

    fn event(&self, name: &str) -> ClassEvent {
        ClassEvent {
            id: ClassId::from(self.ids.next_id()),
            key: EventKey {
                calendar: "aulas".to_owned(),
                event: name.to_owned(),
            },
            title: "Aula de Álgebra".to_owned(),
            start: datetime!(2026-03-10 00:00 UTC),
            end: datetime!(2026-03-11 00:00 UTC),
            all_day: true,
            removed: false,
            chosen: None,
            note: None,
            reserved: None,
            marked: None,
        }
    }
}

#[test]
fn o_adaptador_cumpre_o_contrato() {
    let world = World::new();
    let study = world.space("study");
    let note = world.note(study);
    contract::classes::run(&world.database.classes(), study, note, &world.ids);
}

#[test]
fn a_exclusao_definitiva_da_nota_solta_a_aula() {
    let world = World::new();
    let study = world.space("study");
    let note = world.note(study);
    let repository = world.database.classes();
    let linked = ClassEvent {
        note: Some(ClassNote { note, study }),
        chosen: Some(study),
        ..world.event("um")
    };
    repository
        .apply(std::slice::from_ref(&linked), &[], None)
        .expect("save");

    world.raw.execute("UPDATE note SET deleted_at = 5", []).expect("trash");
    assert_eq!(repository.event(linked.id), Ok(Some(linked.clone())));
    world.raw.execute("DELETE FROM note", []).expect("purge");

    let reopened = Database::open(&world.dir.path().join("brain.db")).expect("reopen");
    let found = reopened.classes().event(linked.id);
    assert_eq!(found, Ok(Some(ClassEvent { note: None, ..linked })));
}

// The reservation is written before the note exists, so nothing can require the note.
#[test]
fn a_reserva_aceita_uma_nota_que_ainda_nao_existe() {
    let world = World::new();
    let study = world.space("study");
    let repository = world.database.classes();
    let note = NoteId::from(world.ids.next_id());
    let reserved = ClassEvent {
        reserved: Some(ClassNote { note, study }),
        ..world.event("um")
    };

    repository
        .apply(std::slice::from_ref(&reserved), &[], None)
        .expect("save");

    assert_eq!(repository.events(), Ok(vec![reserved]));
}

#[test]
fn so_um_estudo_tem_regras_e_uma_troca_recusada_mantem_as_anteriores() {
    let world = World::new();
    let (study, project) = (world.space("study"), world.space("project"));
    let repository = world.database.classes();
    let rule = |study| ClassRule {
        study,
        prefix: "ML".to_owned(),
    };
    repository.replace_rules(&[rule(study)]).expect("rules");

    let refused = repository.replace_rules(&[rule(study), rule(project)]);

    assert!(matches!(refused, Err(ClassRepositoryError::Storage(_))), "{refused:?}");
    assert_eq!(repository.rules(), Ok(vec![rule(study)]));
}

#[test]
fn um_lote_recusado_nao_grava_aula_nem_marcador() {
    let world = World::new();
    let repository = world.database.classes();
    let calendar = classes::SelectedCalendar {
        id: "aulas".to_owned(),
        cursor: None,
        until: None,
    };
    repository
        .replace_calendars(std::slice::from_ref(&calendar))
        .expect("calendar");
    let good = world.event("um");
    let repeated = ClassEvent {
        id: ClassId::from(world.ids.next_id()),
        ..good.clone()
    };
    let cursor = classes::SelectedCalendar {
        cursor: Some("c".to_owned()),
        ..calendar.clone()
    };

    assert!(repository.apply(&[good, repeated], &[], Some(&cursor)).is_err());

    assert_eq!(repository.events(), Ok(Vec::new()));
    assert_eq!(repository.calendars(), Ok(vec![calendar]));
}

impl World {
    fn book(&self, study: SpaceId) -> Sha256 {
        let book = Book {
            sha256: Sha256::from_bytes([7; 32]),
            size: 10,
            title: None,
            authors: Vec::new(),
            language: None,
            cover: None,
        };
        let held = StudyBook {
            space: study,
            book: book.sha256,
            fallback_title: Text::new("livro"),
            position: None,
            added_at: datetime!(2026-03-10 00:00 UTC),
        };
        self.database.books().add(&book, &held).expect("book");
        book.sha256
    }

    fn annotation(&self, space: SpaceId, book: Sha256, class: Option<ClassId>) -> Annotation {
        Annotation {
            id: AnnotationId::from(self.ids.next_id()),
            space,
            book,
            mark: Mark::Underline,
            anchor: Anchor::new("epubcfi(/6/4)".parse().expect("cfi"), "trecho", "", "", "Um"),
            note: Some(Text::new("nota")),
            class,
            created_at: datetime!(2026-03-10 00:00 UTC),
            updated_at: datetime!(2026-03-10 00:00 UTC),
            revision: 3,
        }
    }
}

#[test]
fn a_marcacao_guarda_a_aula_e_a_aula_mostra_o_estudo_dela() {
    let world = World::new();
    let study = world.space("study");
    let book = world.book(study);
    let (books, classes) = (world.database.books(), world.database.classes());
    let (first, second) = (world.event("um"), world.event("dois"));
    classes
        .apply(&[first.clone(), second.clone()], &[], None)
        .expect("classes");
    let made = world.annotation(study, book, Some(first.id));
    let loose = world.annotation(study, book, None);
    books.insert_annotation(&made).expect("insert");
    books.insert_annotation(&loose).expect("insert");

    assert_eq!(books.annotations(study, book), Ok(vec![made.clone(), loose.clone()]));
    assert_eq!(books.annotation(study, made.id), Ok(Some(made.clone())));
    assert_eq!(books.class_annotations(study, first.id), Ok(vec![made.clone()]));
    assert_eq!(
        classes.event(first.id).expect("event").expect("held").marked,
        Some(study)
    );
    let marked: Vec<_> = classes
        .events()
        .expect("events")
        .into_iter()
        .map(|one| one.marked)
        .collect();
    assert_eq!(marked, [Some(study), None]);

    books.assign(study, made.id, Some(second.id)).expect("assign");
    let moved = Annotation {
        class: Some(second.id),
        ..made
    };
    assert_eq!(books.class_annotations(study, first.id), Ok(vec![]));
    assert_eq!(books.class_annotations(study, second.id), Ok(vec![moved.clone()]));
    books.assign(study, moved.id, None).expect("release");
    assert_eq!(
        books.annotation(study, moved.id),
        Ok(Some(Annotation { class: None, ..moved }))
    );
    let elsewhere = world.space("study");
    assert_eq!(
        books.assign(elsewhere, loose.id, None),
        Err(BookRepositoryError::NotFound)
    );
}

#[test]
fn falha_no_vinculo_nao_deixa_marcacao_gravada() {
    let world = World::new();
    let study = world.space("study");
    let book = world.book(study);
    let missing = ClassId::from(world.ids.next_id());

    let refused = world
        .database
        .books()
        .insert_annotation(&world.annotation(study, book, Some(missing)));

    assert_eq!(refused, Err(BookRepositoryError::NotFound));
    assert_eq!(world.database.books().annotations(study, book), Ok(vec![]));
}

#[test]
fn a_aula_que_ganhou_marcacao_antes_da_escrita_fica_como_removida() {
    let world = World::new();
    let study = world.space("study");
    let book = world.book(study);
    let classes = world.database.classes();
    let (marked, plain) = (world.event("um"), world.event("dois"));
    classes
        .apply(&[marked.clone(), plain.clone()], &[], None)
        .expect("classes");
    let made = world.annotation(study, book, Some(marked.id));
    world.database.books().insert_annotation(&made).expect("insert");

    classes.apply(&[], &[marked.id, plain.id], None).expect("delete");

    let kept = ClassEvent {
        removed: true,
        marked: Some(study),
        ..marked
    };
    assert_eq!(classes.events(), Ok(vec![kept]));
}

#[test]
fn o_ultimo_livro_da_aula_sai_com_o_livro() {
    let world = World::new();
    let study = world.space("study");
    let book = world.book(study);
    let (books, classes) = (world.database.books(), world.database.classes());
    let event = world.event("um");
    classes.apply(std::slice::from_ref(&event), &[], None).expect("class");

    assert_eq!(books.last_book(study, event.id), Ok(None));
    books.set_last_book(study, event.id, book).expect("set");
    books.set_last_book(study, event.id, book).expect("again");
    assert_eq!(books.last_book(study, event.id), Ok(Some(book)));
    books
        .remove_book(study, book, reading::Marks::default())
        .expect("remove");
    assert_eq!(books.last_book(study, event.id), Ok(None));
    assert_eq!(classes.event(event.id), Ok(Some(event)));
}
