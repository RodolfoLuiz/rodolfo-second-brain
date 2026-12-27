use kernel::{NoteId, SpaceId};
use notes::{Author, Note, NoteDraft, NoteEdit, NoteError, Notes};

const TITLE_LIMIT: usize = 200;
const COPY: &str = " (cópia do seu texto)";
const PREVIOUS: &str = " (versão anterior)";

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Content {
    pub title: String,
    pub tags: String,
    pub body: String,
}

impl Content {
    fn of(note: &Note) -> Self {
        Self {
            title: note.title.as_str().to_owned(),
            tags: note.tags.iter().map(|tag| tag.as_str()).collect::<Vec<_>>().join(", "),
            body: note.body.as_str().to_owned(),
        }
    }

    fn tag_names(&self) -> Vec<&str> {
        self.tags
            .split(',')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .collect()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Draft {
    pub id: NoteId,
    pub space: SpaceId,
    pub author: Author,
    pub current: Content,
    saved: Content,
    revision: u64,
    pub conflict: bool,
}

impl Draft {
    pub fn open(note: &Note) -> Self {
        let content = Content::of(note);
        Self {
            id: note.id,
            space: note.space,
            author: note.author,
            current: content.clone(),
            saved: content,
            revision: note.revision,
            conflict: false,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.current != self.saved
    }

    // An invalid title or tag never holds the text back: the rest is saved and the error reported.
    pub fn save(&mut self, notes: &Notes<'_>) -> Result<(), NoteError> {
        if !self.is_dirty() {
            return Ok(());
        }
        match self.write(notes, true, true) {
            Err(refused @ (NoteError::EmptyTitle | NoteError::InvalidTitle)) => {
                self.write(notes, false, true)
                    .or_else(|_| self.write(notes, false, false))?;
                Err(refused)
            }
            Err(refused @ NoteError::InvalidTag) => {
                self.write(notes, true, false)?;
                Err(refused)
            }
            other => other,
        }
    }

    fn write(&mut self, notes: &Notes<'_>, title: bool, tags: bool) -> Result<(), NoteError> {
        let content = self.current.clone();
        let names = content.tag_names();
        let edit = NoteEdit {
            title: title.then_some(content.title.as_str()),
            body: Some(&content.body),
            tags: tags.then_some(names.as_slice()),
        };
        match notes.save(self.id, self.revision, edit) {
            Ok(note) => {
                self.revision = note.revision;
                self.author = note.author;
                self.conflict = false;
                if title {
                    self.saved.title = content.title.clone();
                }
                if tags {
                    self.saved.tags = content.tags.clone();
                }
                self.saved.body = content.body.clone();
                Ok(())
            }
            Err(error) => {
                self.conflict = error == NoteError::Conflict;
                Err(error)
            }
        }
    }

    pub fn keep_mine_as_copy(&mut self, notes: &Notes<'_>) -> Result<Note, NoteError> {
        let stored = notes.open(self.id)?;
        let tags = self.current.tag_names();
        let title = suffixed(&self.current.title, stored.title.as_str(), COPY);
        let copy = notes.create(
            self.space,
            NoteDraft {
                title: &title,
                body: &self.current.body,
                tags: &tags,
            },
        )?;
        *self = Self::open(&stored);
        Ok(copy)
    }

    pub fn overwrite_keeping_stored_copy(&mut self, notes: &Notes<'_>) -> Result<Note, NoteError> {
        let stored = notes.open(self.id)?;
        let tags: Vec<&str> = stored.tags.iter().map(|tag| tag.as_str()).collect();
        let title = suffixed(stored.title.as_str(), stored.title.as_str(), PREVIOUS);
        let previous = notes.create(
            self.space,
            NoteDraft {
                title: &title,
                body: stored.body.as_str(),
                tags: &tags,
            },
        )?;
        self.revision = stored.revision;
        self.saved = Content::of(&stored);
        self.conflict = false;
        self.save(notes)?;
        Ok(previous)
    }
}

fn suffixed(wanted: &str, fallback: &str, suffix: &str) -> String {
    let base = if notes::Title::new(wanted).is_ok() {
        wanted.trim()
    } else {
        fallback
    };
    let room = TITLE_LIMIT - suffix.chars().count();
    base.chars().take(room).chain(suffix.chars()).collect()
}
