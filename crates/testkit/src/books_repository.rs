use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kernel::{AnnotationId, Cfi, ClassId, Sha256, SpaceId};
use reading::{
    Annotation, Book, BookRemoval, BookRepository, BookRepositoryError, Marks, Removal, ShelfBook, StudyBook,
};

type Outcome<T> = Result<T, BookRepositoryError>;

#[derive(Debug, Default)]
struct State {
    books: BTreeMap<Sha256, Book>,
    studies: BTreeMap<(SpaceId, Sha256), StudyBook>,
    annotations: BTreeMap<AnnotationId, Annotation>,
    last_books: BTreeMap<ClassId, (SpaceId, Sha256)>,
}

impl State {
    fn find(&self, space: SpaceId, book: Sha256) -> Option<ShelfBook> {
        let study = self.studies.get(&(space, book))?.clone();
        let book = self.books.get(&book)?.clone();
        Some(ShelfBook { book, study })
    }
}

#[derive(Debug, Default, Clone)]
pub struct InMemoryBooks {
    state: Arc<Mutex<State>>,
}

impl InMemoryBooks {
    pub fn book_count(&self) -> usize {
        self.lock().books.len()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl BookRepository for InMemoryBooks {
    fn add(&self, book: &Book, study: &StudyBook) -> Outcome<ShelfBook> {
        let mut state = self.lock();
        let book = state.books.entry(book.sha256).or_insert_with(|| book.clone()).clone();
        let key = (study.space, study.book);
        let study = state.studies.entry(key).or_insert_with(|| study.clone()).clone();
        Ok(ShelfBook { book, study })
    }

    fn find(&self, space: SpaceId, book: Sha256) -> Outcome<Option<ShelfBook>> {
        Ok(self.lock().find(space, book))
    }

    fn shelf(&self, space: SpaceId) -> Outcome<Vec<ShelfBook>> {
        let state = self.lock();
        let mut shelf: Vec<ShelfBook> = state
            .studies
            .keys()
            .filter(|(owner, _)| *owner == space)
            .filter_map(|(owner, book)| state.find(*owner, *book))
            .collect();
        shelf.sort_by_key(|entry| (entry.study.added_at, entry.study.book));
        Ok(shelf)
    }

    fn set_position(&self, space: SpaceId, book: Sha256, position: &Cfi) -> Outcome<()> {
        let mut state = self.lock();
        let study = state.studies.get_mut(&(space, book));
        study.ok_or(BookRepositoryError::NotFound)?.position = Some(position.clone());
        Ok(())
    }

    fn insert_annotation(&self, annotation: &Annotation) -> Outcome<()> {
        let mut state = self.lock();
        if state.annotations.contains_key(&annotation.id) {
            return Err(BookRepositoryError::DuplicateId);
        }
        if !state.studies.contains_key(&(annotation.space, annotation.book)) {
            return Err(BookRepositoryError::NotFound);
        }
        state.annotations.insert(annotation.id, annotation.clone());
        Ok(())
    }

    fn update_annotation(&self, annotation: &Annotation, expected: u64) -> Outcome<()> {
        let mut state = self.lock();
        let stored = state
            .annotations
            .get_mut(&annotation.id)
            .filter(|stored| stored.space == annotation.space && stored.book == annotation.book)
            .ok_or(BookRepositoryError::NotFound)?;
        if stored.revision != expected {
            return Err(BookRepositoryError::Conflict);
        }
        stored.mark = annotation.mark;
        stored.note.clone_from(&annotation.note);
        stored.updated_at = annotation.updated_at;
        stored.revision = annotation.revision;
        Ok(())
    }

    fn annotation(&self, space: SpaceId, id: AnnotationId) -> Outcome<Option<Annotation>> {
        let found = self.lock().annotations.get(&id).cloned();
        Ok(found.filter(|annotation| annotation.space == space))
    }

    fn annotations(&self, space: SpaceId, book: Sha256) -> Outcome<Vec<Annotation>> {
        let mut found: Vec<Annotation> = self
            .lock()
            .annotations
            .values()
            .filter(|annotation| annotation.space == space && annotation.book == book)
            .cloned()
            .collect();
        found.sort_by_key(|annotation| (annotation.created_at, annotation.id));
        Ok(found)
    }

    fn remove_annotation(&self, space: SpaceId, id: AnnotationId, with_note: bool) -> Outcome<Removal> {
        let mut state = self.lock();
        let stored = state
            .annotations
            .get(&id)
            .filter(|stored| stored.space == space)
            .ok_or(BookRepositoryError::NotFound)?;
        if stored.note.is_some() && !with_note {
            return Ok(Removal::KeptForNote);
        }
        state.annotations.remove(&id);
        Ok(Removal::Removed)
    }

    fn assign(&self, space: SpaceId, id: AnnotationId, class: Option<ClassId>) -> Outcome<()> {
        let mut state = self.lock();
        let stored = state.annotations.get_mut(&id).filter(|stored| stored.space == space);
        stored.ok_or(BookRepositoryError::NotFound)?.class = class;
        Ok(())
    }

    fn class_annotations(&self, space: SpaceId, class: ClassId) -> Outcome<Vec<Annotation>> {
        let mut found: Vec<Annotation> = self.lock().annotations.values().cloned().collect();
        found.retain(|annotation| annotation.space == space && annotation.class == Some(class));
        found.sort_by_key(|annotation| (annotation.created_at, annotation.id));
        Ok(found)
    }

    fn last_book(&self, space: SpaceId, class: ClassId) -> Outcome<Option<Sha256>> {
        let held = self.lock().last_books.get(&class).copied();
        Ok(held.filter(|(owner, _)| *owner == space).map(|(_, book)| book))
    }

    fn set_last_book(&self, space: SpaceId, class: ClassId, book: Sha256) -> Outcome<()> {
        let mut state = self.lock();
        if !state.studies.contains_key(&(space, book)) {
            return Err(BookRepositoryError::NotFound);
        }
        state.last_books.insert(class, (space, book));
        Ok(())
    }

    fn remove_book(&self, space: SpaceId, book: Sha256, expected: Marks) -> Outcome<BookRemoval> {
        let mut state = self.lock();
        if !state.studies.contains_key(&(space, book)) {
            return Err(BookRepositoryError::NotFound);
        }
        let held = |one: &Annotation| one.space == space && one.book == book;
        let now = Marks {
            total: state.annotations.values().filter(|one| held(one)).count(),
            notes: state
                .annotations
                .values()
                .filter(|one| held(one) && one.note.is_some())
                .count(),
        };
        if now != expected {
            return Ok(BookRemoval::Changed(now));
        }
        state.annotations.retain(|_, one| !held(one));
        state.studies.remove(&(space, book));
        state.last_books.retain(|_, held| *held != (space, book));
        Ok(BookRemoval::Removed)
    }
}
