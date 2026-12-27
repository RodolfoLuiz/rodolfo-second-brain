use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kernel::{NoteId, Sha256, SpaceId, TemplateId};
use notes::{
    Attachment, Citation, Note, NoteChange, NoteRepository, NoteRepositoryError, NoteSummary, NoteTemplate, StoredLink,
};
use time::OffsetDateTime;

type Outcome<T> = Result<T, NoteRepositoryError>;

#[derive(Debug, Default)]
struct State {
    notes: BTreeMap<NoteId, Note>,
    links: BTreeMap<NoteId, BTreeMap<String, StoredLink>>,
    attachments: Vec<Attachment>,
    templates: BTreeMap<TemplateId, NoteTemplate>,
}

impl State {
    fn write(&mut self, change: NoteChange<'_>) {
        let note = change.note;
        let mut stored = note.clone();
        stored.tags.sort_by(|one, other| one.key().cmp(other.key()));
        self.notes.insert(note.id, stored);

        let links = self.links.entry(note.id).or_default();
        let previous = std::mem::take(links);
        for link in change.links {
            let key = link.title.key().to_owned();
            let old = previous.get(&key);
            let title = old.map_or(&link.title, |old| &old.title).clone();
            let target = link.target.or_else(|| old.and_then(|old| old.target));
            links.insert(key, StoredLink { title, target });
        }
        for binding in change.bindings {
            let link = self.links.get_mut(&binding.source);
            if let Some(link) = link.and_then(|links| links.get_mut(binding.title.key())) {
                link.target = Some(binding.target);
            }
        }
        for attachment in change.attachments {
            self.attach(attachment);
        }
    }

    fn attach(&mut self, attachment: &Attachment) -> Attachment {
        let same = |other: &&Attachment| other.note == attachment.note && other.sha256 == attachment.sha256;
        if let Some(existing) = self.attachments.iter().find(same) {
            return existing.clone();
        }
        self.attachments.push(attachment.clone());
        attachment.clone()
    }
}

#[derive(Debug, Default, Clone)]
pub struct InMemoryNotes {
    state: Arc<Mutex<State>>,
}

impl InMemoryNotes {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl NoteRepository for InMemoryNotes {
    fn insert(&self, change: NoteChange<'_>) -> Outcome<()> {
        let mut state = self.lock();
        if state.notes.contains_key(&change.note.id) {
            return Err(NoteRepositoryError::DuplicateId);
        }
        state.write(change);
        Ok(())
    }

    fn update(&self, change: NoteChange<'_>, expected: u64) -> Outcome<()> {
        let mut state = self.lock();
        let current = state.notes.get(&change.note.id).ok_or(NoteRepositoryError::NotFound)?;
        if current.revision != expected {
            return Err(NoteRepositoryError::Conflict);
        }
        state.write(change);
        Ok(())
    }

    fn find(&self, id: NoteId) -> Outcome<Option<Note>> {
        Ok(self.lock().notes.get(&id).cloned())
    }

    fn in_space(&self, space: SpaceId) -> Outcome<Vec<Note>> {
        let state = self.lock();
        let found = state.notes.values().filter(|note| note.space == space);
        Ok(found.cloned().collect())
    }

    fn links(&self, id: NoteId) -> Outcome<Vec<StoredLink>> {
        let state = self.lock();
        let links = state.links.get(&id).into_iter().flatten();
        Ok(links.map(|(_, link)| link.clone()).collect())
    }

    fn titled(&self, spaces: &[SpaceId], key: &str) -> Outcome<Vec<NoteSummary>> {
        let state = self.lock();
        let found = state
            .notes
            .values()
            .filter(|note| !note.is_trashed() && spaces.contains(&note.space) && note.title.key() == key);
        Ok(found.map(Note::summary).collect())
    }

    fn citations(&self, spaces: &[SpaceId], target: NoteId, key: &str) -> Outcome<Vec<Citation>> {
        let state = self.lock();
        let mut found = Vec::new();
        for note in state.notes.values().filter(|note| spaces.contains(&note.space)) {
            for (link_key, link) in state.links.get(&note.id).into_iter().flatten() {
                if link_key == key || link.target.is_some_and(|bound| bound.note == target) {
                    found.push(Citation {
                        source: note.summary(),
                        trashed: note.is_trashed(),
                        link: link.clone(),
                    });
                }
            }
        }
        Ok(found)
    }

    fn trashed_until(&self, cutoff: OffsetDateTime) -> Outcome<Vec<NoteSummary>> {
        let state = self.lock();
        let found = state
            .notes
            .values()
            .filter(|note| note.deleted_at.is_some_and(|at| at <= cutoff));
        Ok(found.map(Note::summary).collect())
    }

    fn purge(&self, id: NoteId, cutoff: OffsetDateTime) -> Outcome<bool> {
        let mut state = self.lock();
        let expired = state
            .notes
            .get(&id)
            .is_some_and(|note| note.deleted_at.is_some_and(|at| at <= cutoff));
        if !expired {
            return Ok(false);
        }
        state.notes.remove(&id);
        state.links.remove(&id);
        state.attachments.retain(|attachment| attachment.note != id);
        for link in state.links.values_mut().flat_map(BTreeMap::values_mut) {
            if link.target.is_some_and(|bound| bound.note == id) {
                link.target = None;
            }
        }
        Ok(true)
    }

    fn add_attachment(&self, attachment: &Attachment) -> Outcome<Attachment> {
        let mut state = self.lock();
        let owner = state.notes.get(&attachment.note);
        if owner.is_none_or(|note| note.space != attachment.space) {
            return Err(NoteRepositoryError::NotFound);
        }
        Ok(state.attach(attachment))
    }

    fn attachments(&self, note: NoteId) -> Outcome<Vec<Attachment>> {
        let state = self.lock();
        let mut found: Vec<_> = state
            .attachments
            .iter()
            .filter(|one| one.note == note)
            .cloned()
            .collect();
        found.sort_by_key(|attachment| attachment.id);
        Ok(found)
    }

    fn attachment_in_space(&self, space: SpaceId, hash: Sha256) -> Outcome<Option<Attachment>> {
        let state = self.lock();
        let found = state
            .attachments
            .iter()
            .filter(|one| one.space == space && one.sha256 == hash);
        Ok(found.min_by_key(|attachment| attachment.id).cloned())
    }

    fn insert_template(&self, template: &NoteTemplate) -> Outcome<()> {
        let mut state = self.lock();
        if state.templates.contains_key(&template.id) {
            return Err(NoteRepositoryError::DuplicateId);
        }
        let clash = |other: &NoteTemplate| other.space == template.space && other.name.key() == template.name.key();
        if state.templates.values().any(clash) {
            return Err(NoteRepositoryError::NameTaken);
        }
        state.templates.insert(template.id, template.clone());
        Ok(())
    }

    fn templates(&self, space: SpaceId) -> Outcome<Vec<NoteTemplate>> {
        let state = self.lock();
        let found = state.templates.values().filter(|template| template.space == space);
        Ok(found.cloned().collect())
    }

    fn delete_template(&self, space: SpaceId, id: TemplateId) -> Outcome<()> {
        let mut state = self.lock();
        if state.templates.get(&id).is_none_or(|template| template.space != space) {
            return Err(NoteRepositoryError::NotFound);
        }
        state.templates.remove(&id);
        Ok(())
    }
}
