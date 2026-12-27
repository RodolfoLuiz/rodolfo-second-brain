#![cfg(test)]

use driving_desktop::draft::Draft;
use notes::{Note, NoteDraft, NoteEdit, NoteError, Notes, Ports};
use testkit::{FakeClock, FakeSpaces, InMemoryBlobs, InMemoryNotes, SequentialIds};
use time::macros::{datetime, offset};

struct World {
    spaces: FakeSpaces,
    repository: InMemoryNotes,
    blobs: InMemoryBlobs,
    clock: FakeClock,
    ids: SequentialIds,
}

impl World {
    fn new() -> Self {
        Self {
            spaces: FakeSpaces::default(),
            repository: InMemoryNotes::default(),
            blobs: InMemoryBlobs::default(),
            clock: FakeClock::new(datetime!(2026-12-26 12:00 UTC), offset!(-3)),
            ids: SequentialIds::default(),
        }
    }

    fn notes(&self) -> Notes<'_> {
        Notes::new(Ports {
            repository: &self.repository,
            reach: &self.spaces,
            blobs: &self.blobs,
            clock: &self.clock,
            ids: &self.ids,
        })
    }

    fn note(&self, body: &str) -> (Note, Draft) {
        let space = self.spaces.study("ML");
        let note = self
            .notes()
            .create(
                space,
                NoteDraft {
                    title: "Aula",
                    body,
                    tags: &["b", "a"],
                },
            )
            .expect("note");
        let draft = Draft::open(&note);
        (note, draft)
    }

    fn stored(&self, id: kernel::NoteId) -> Note {
        self.notes().open(id).expect("stored")
    }
}

#[test]
fn saving_writes_only_when_something_changed() {
    let world = World::new();
    let (note, mut draft) = world.note("um");
    draft.save(&world.notes()).expect("nothing to save");
    assert_eq!(world.stored(note.id).revision, 1);
    draft.current.body = "dois".to_owned();
    assert!(draft.is_dirty());
    draft.save(&world.notes()).expect("save");
    assert!(!draft.is_dirty());
    let stored = world.stored(note.id);
    assert_eq!((stored.body.as_str(), stored.revision), ("dois", 2));
}

#[test]
fn invalid_title_keeps_what_was_typed_and_still_saves_the_text() {
    let world = World::new();
    let (note, mut draft) = world.note("um");
    draft.current.title = "  ".to_owned();
    draft.current.body = "dois".to_owned();
    assert_eq!(draft.save(&world.notes()), Err(NoteError::EmptyTitle));
    assert!(draft.is_dirty());
    assert_eq!(draft.current.title, "  ");
    let stored = world.stored(note.id);
    assert_eq!((stored.title.as_str(), stored.body.as_str()), ("Aula", "dois"));
}

#[test]
fn refused_save_keeps_the_text() {
    let world = World::new();
    let (note, mut draft) = world.note("um");
    world.spaces.archive(note.space);
    draft.current.body = "dois".to_owned();
    assert_eq!(draft.save(&world.notes()), Err(NoteError::SpaceArchived));
    assert!(draft.is_dirty());
    assert_eq!(draft.current.body, "dois");
}

fn conflicting(world: &World) -> (Note, Draft) {
    let (note, mut draft) = world.note("original");
    let edit = NoteEdit {
        body: Some("de outra gravação"),
        ..NoteEdit::default()
    };
    world.notes().save(note.id, 1, edit).expect("other writer");
    draft.current.body = "meu texto".to_owned();
    assert_eq!(draft.save(&world.notes()), Err(NoteError::Conflict));
    assert!(draft.conflict);
    (note, draft)
}

#[test]
fn conflict_can_keep_my_text_in_a_new_note() {
    let world = World::new();
    let (note, mut draft) = conflicting(&world);
    let copy = draft.keep_mine_as_copy(&world.notes()).expect("copy");
    assert_eq!(copy.body.as_str(), "meu texto");
    assert_eq!(copy.title.as_str(), "Aula (cópia do seu texto)");
    assert_eq!(world.stored(note.id).body.as_str(), "de outra gravação");
    assert_eq!(draft.current.body, "de outra gravação");
    assert!(!draft.conflict && !draft.is_dirty());
}

#[test]
fn conflict_can_overwrite_after_keeping_the_stored_version() {
    let world = World::new();
    let (note, mut draft) = conflicting(&world);
    let previous = draft.overwrite_keeping_stored_copy(&world.notes()).expect("overwrite");
    assert_eq!(previous.body.as_str(), "de outra gravação");
    assert_eq!(previous.title.as_str(), "Aula (versão anterior)");
    assert_eq!(world.stored(note.id).body.as_str(), "meu texto");
    assert!(!draft.conflict && !draft.is_dirty());
}
