#![allow(dead_code)]

use kernel::{NoteId, SpaceId};
use notes::{Note, NoteDraft, NoteEdit, NoteError, NoteLink, Notes, Ports};
use testkit::{FakeClock, FakeSpaces, InMemoryBlobs, InMemoryNotes, SequentialIds};
use time::macros::datetime;
use time::{Duration, UtcOffset};

pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\nsintetica";

pub struct World {
    pub repository: InMemoryNotes,
    pub spaces: FakeSpaces,
    pub blobs: InMemoryBlobs,
    pub clock: FakeClock,
    pub ids: SequentialIds,
}

impl Default for World {
    fn default() -> Self {
        Self {
            repository: InMemoryNotes::default(),
            spaces: FakeSpaces::default(),
            blobs: InMemoryBlobs::default(),
            clock: FakeClock::new(datetime!(2026-03-10 01:30 UTC), UtcOffset::UTC),
            ids: SequentialIds::default(),
        }
    }
}

impl World {
    pub fn notes(&self) -> Notes<'_> {
        Notes::new(Ports {
            repository: &self.repository,
            reach: &self.spaces,
            blobs: &self.blobs,
            clock: &self.clock,
            ids: &self.ids,
        })
    }

    pub fn study(&self, name: &str) -> SpaceId {
        self.spaces.study(name)
    }

    pub fn note(&self, space: SpaceId, title: &str, body: &str) -> Note {
        let draft = NoteDraft { title, body, tags: &[] };
        self.notes().create(space, draft).expect("create")
    }

    pub fn open(&self, id: NoteId) -> Note {
        self.notes().open(id).expect("open")
    }

    pub fn edit(&self, id: NoteId, edit: NoteEdit<'_>) -> Result<Note, NoteError> {
        let revision = self.open(id).revision;
        self.notes().save(id, revision, edit)
    }

    pub fn write(&self, id: NoteId, body: &str) -> Note {
        let edit = NoteEdit {
            body: Some(body),
            ..NoteEdit::default()
        };
        self.edit(id, edit).expect("save")
    }

    pub fn rename(&self, id: NoteId, title: &str) -> Note {
        let edit = NoteEdit {
            title: Some(title),
            ..NoteEdit::default()
        };
        self.edit(id, edit).expect("rename")
    }

    pub fn links(&self, id: NoteId) -> Vec<NoteLink> {
        self.notes().links(id).expect("links")
    }

    pub fn targets(&self, id: NoteId) -> Vec<Option<NoteId>> {
        let links = self.links(id).into_iter();
        links.map(|link| link.target.map(|found| found.note.id)).collect()
    }

    pub fn citing(&self, id: NoteId) -> Vec<NoteId> {
        let found = self.notes().backlinks(id).expect("backlinks");
        found.into_iter().map(|summary| summary.id).collect()
    }

    pub fn found(&self, space: SpaceId, query: &str) -> Vec<NoteId> {
        let found = self.notes().quick_open(space, query).expect("quick open");
        found.into_iter().map(|summary| summary.id).collect()
    }

    pub fn days(&self, days: i64) {
        self.clock.advance(Duration::days(days));
    }
}
