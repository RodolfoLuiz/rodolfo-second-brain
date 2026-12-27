#![cfg(test)]

use std::sync::Arc;

use adapter_sqlite::Database;
use adapter_system::{DataRoot, FsBlobStore, UuidV7Generator};
use app::{SpacesReach, open_data};
use classes::{ClassNotes, ClassStudies, Classes, Delta, Lookup, NoteState, Occurrence, Ports, StudyState};
use kernel::{Clock, IdGenerator, NoteId, SpaceId};
use notes::{NoteDraft, NoteRepository, Notes, Ports as NotePorts};
use spaces::{SpaceKind, Spaces};
use testkit::{FakeCalendar, FakeClock, InMemoryClasses};
use time::Duration;
use time::macros::{datetime, offset};

struct Active;

impl ClassStudies for Active {
    fn state(&self, _space: SpaceId) -> Result<StudyState, Lookup> {
        Ok(StudyState::Active)
    }
}

struct RealNotes {
    database: Database,
    data: DataRoot,
    clock: Arc<FakeClock>,
    ids: Arc<dyn IdGenerator>,
}

impl RealNotes {
    fn with<T>(&self, run: impl FnOnce(Notes<'_>) -> T) -> T {
        let spaces = self.database.spaces();
        let reach = SpacesReach(Spaces::new(&spaces, self.ids.as_ref()));
        let (repository, blobs) = (self.database.notes(), FsBlobStore::new(self.data.blobs()));
        run(Notes::new(NotePorts {
            repository: &repository,
            reach: &reach,
            blobs: &blobs,
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        }))
    }
}

impl ClassNotes for RealNotes {
    fn create(&self, id: NoteId, study: SpaceId, title: &str) -> Result<(), Lookup> {
        let draft = NoteDraft {
            title,
            body: "",
            tags: &[],
        };
        let note = self.with(|notes| notes.create_with_id(id, study, draft));
        note.map(drop).map_err(|_| Lookup::Notes)
    }

    fn state(&self, note: NoteId) -> Result<NoteState, Lookup> {
        let found = self.database.notes().find(note).map_err(|_| Lookup::Notes)?;
        Ok(match found {
            None => NoteState::Gone,
            Some(note) if note.is_trashed() => NoteState::Trashed,
            Some(_) => NoteState::Live,
        })
    }
}

#[test]
fn aula_recorrente() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data = DataRoot::new(dir.path().to_owned());
    let database = open_data(&data).expect("data");
    let clock = Arc::new(FakeClock::new(datetime!(2026-03-10 12:00 UTC), offset!(-3)));
    let ids: Arc<dyn IdGenerator> = Arc::new(UuidV7Generator::new(clock.clone() as Arc<dyn Clock>));
    let spaces = database.spaces();
    let study = Spaces::new(&spaces, ids.as_ref())
        .create(SpaceKind::Study, "ML")
        .expect("study")
        .id;
    let notes = RealNotes {
        database: database.clone(),
        data: data.clone(),
        clock: clock.clone(),
        ids: ids.clone(),
    };
    let repository = InMemoryClasses::default();
    let classes = Classes::new(Ports {
        repository: &repository,
        studies: &Active,
        notes: &notes,
        clock: clock.as_ref(),
        ids: ids.as_ref(),
    });
    classes.add_rule(study, "ML").expect("rule");
    classes.select_calendars(&["aulas"]).expect("calendars");
    let weekly = (0..3).map(|week| {
        let start = datetime!(2026-03-09 13:00 UTC) + Duration::weeks(week);
        Occurrence {
            event: format!("semanal_{week}"),
            title: "ML [turma A]".to_owned(),
            start,
            end: start + Duration::hours(2),
            all_day: false,
        }
    });
    let calendar = FakeCalendar::default();
    calendar.answer(Ok(Delta {
        changed: weekly.collect(),
        removed: Vec::new(),
        cursor: None,
    }));
    classes.refresh(&calendar).expect("refresh");
    let listed = classes.list(study).expect("list");
    assert_eq!(listed.len(), 3);

    let opened: Vec<NoteId> = listed
        .iter()
        .map(|view| classes.open_note(view.event.id).expect("note"))
        .collect();

    let titles: Vec<String> = opened
        .iter()
        .map(|&note| {
            notes
                .with(|notes| notes.open(note))
                .expect("note")
                .title
                .as_str()
                .to_owned()
        })
        .collect();
    assert_eq!(
        titles,
        [
            "ML turma A (09/03/2026)",
            "ML turma A (16/03/2026)",
            "ML turma A (23/03/2026)"
        ]
    );
    let again: Vec<NoteId> = listed
        .iter()
        .map(|view| classes.open_note(view.event.id).expect("note"))
        .collect();
    assert_eq!(again, opened);
}
