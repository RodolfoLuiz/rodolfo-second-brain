#![cfg(test)]

use adapter_sqlite::Database;
use classes::{ClassEvent, ClassNote, ClassRepository, ClassRepositoryError, ClassRule, EventKey};
use kernel::{ClassId, IdGenerator, NoteId, SpaceId};
use rusqlite::Connection;
use tempfile::TempDir;
use testkit::{SequentialIds, contract};
use time::macros::datetime;

struct World {
    dir: TempDir,
    database: Database,
    raw: Connection,
    ids: SequentialIds,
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
