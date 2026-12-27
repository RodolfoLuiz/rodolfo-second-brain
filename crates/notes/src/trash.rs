use kernel::NoteId;
use time::{Duration, OffsetDateTime};

use crate::{Note, NoteChange, NoteError, Notes, TRASH_DAYS};

impl Notes<'_> {
    pub fn trash(&self, id: NoteId) -> Result<(), NoteError> {
        let note = self.live(id)?;
        self.active_reach(note.space)?;
        let deleted_at = Some(self.now()?);
        self.rewrite(Note { deleted_at, ..note })?;
        Ok(())
    }

    pub fn trashed(&self, space: kernel::SpaceId) -> Result<Vec<Note>, NoteError> {
        let cutoff = self.cutoff()?;
        let mut notes = self.ports.repository.in_space(space)?;
        notes.retain(|note| note.deleted_at.is_some_and(|at| at > cutoff));
        Ok(notes)
    }

    pub fn restore(&self, id: NoteId) -> Result<Note, NoteError> {
        let note = self.ports.repository.find(id)?.ok_or(NoteError::NotFound)?;
        let deleted_at = note.deleted_at.ok_or(NoteError::NotFound)?;
        self.active_reach(note.space)?;
        if deleted_at <= self.cutoff()? {
            return Err(NoteError::Expired);
        }
        self.rewrite(Note {
            deleted_at: None,
            ..note
        })
    }

    // Archiving deletes nothing, so archived spaces are skipped.
    pub fn purge_expired(&self) -> Result<usize, NoteError> {
        let cutoff = self.cutoff()?;
        let mut purged = 0;
        for note in self.ports.repository.trashed_until(cutoff)? {
            if self.reach(note.space)?.is_active() && self.ports.repository.purge(note.id, cutoff)? {
                purged += 1;
            }
        }
        Ok(purged)
    }

    fn cutoff(&self) -> Result<OffsetDateTime, NoteError> {
        Ok(self.now()? - Duration::days(TRASH_DAYS))
    }

    fn rewrite(&self, note: Note) -> Result<Note, NoteError> {
        let expected = note.revision;
        let note = Note {
            revision: expected + 1,
            ..note
        };
        let links = self.ports.repository.links(note.id)?;
        let change = NoteChange {
            note: &note,
            links: &links,
            bindings: &[],
            attachments: &[],
        };
        self.ports.repository.update(change, expected)?;
        Ok(note)
    }
}
