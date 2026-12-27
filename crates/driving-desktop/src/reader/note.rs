use kernel::{AnnotationId, SpaceId};
use reading::{Annotation, Reading, ReadingError};

#[derive(Clone, PartialEq, Eq)]
pub struct MarkNote {
    pub id: AnnotationId,
    pub text: String,
    saved: String,
    revision: u64,
    pub conflict: bool,
}

fn stored(annotation: &Annotation) -> String {
    annotation
        .note
        .as_ref()
        .map(|note| note.as_str().to_owned())
        .unwrap_or_default()
}

impl MarkNote {
    pub fn open(annotation: &Annotation) -> Self {
        let text = stored(annotation);
        Self {
            id: annotation.id,
            saved: text.clone(),
            text,
            revision: annotation.revision,
            conflict: false,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.text != self.saved && !(self.text.trim().is_empty() && self.saved.is_empty())
    }

    pub fn accept(&mut self, annotation: &Annotation) {
        if stored(annotation) == self.saved {
            self.revision = annotation.revision;
        }
    }

    pub fn save(&mut self, reading: &Reading<'_>, space: SpaceId) -> Result<(), ReadingError> {
        if !self.is_dirty() {
            return Ok(());
        }
        match reading.set_note(space, self.id, self.revision, Some(&self.text)) {
            Ok(annotation) => {
                self.revision = annotation.revision;
                self.saved = stored(&annotation);
                self.conflict = false;
                if !self.saved.is_empty() {
                    self.text = self.saved.clone();
                }
                Ok(())
            }
            Err(error) => {
                self.conflict = error == ReadingError::Conflict;
                Err(error)
            }
        }
    }

    pub fn merge(&mut self, reading: &Reading<'_>, space: SpaceId) -> Result<(), ReadingError> {
        let other = reading.annotation(space, self.id)?;
        let theirs = stored(&other);
        if !theirs.is_empty() && theirs != self.text {
            self.text = format!("{theirs}\n\n---\n\n{}", self.text);
        }
        self.revision = other.revision;
        self.saved = theirs;
        self.save(reading, space)
    }
}
