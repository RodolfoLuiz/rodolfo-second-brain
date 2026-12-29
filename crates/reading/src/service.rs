use std::collections::BTreeMap;

use kernel::{AnnotationId, BlobError, BlobStore, Cfi, ClassId, Clock, IdGenerator, Sha256, SourceRef, SpaceId};
use time::OffsetDateTime;

use crate::order::book_order;
use crate::text::line;
use crate::{
    Anchor, Annotation, Book, BookRemoval, BookRepository, BookRepositoryError, Cover, CoverImage, EpubError,
    EpubInspector, MAX_BOOK_BYTES, MAX_QUOTE_CHARS, Mark, Marks, Removal, ShelfBook, SpaceState, StudyBook,
    StudyClasses, StudyClassesError, StudySpaces, StudySpacesError, Text, UNTITLED,
};

const MAX_TITLE_CHARS: usize = 500;
const MAX_AUTHORS: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReadingError {
    #[error("espaço não encontrado")]
    SpaceNotFound,
    #[error("o espaço está arquivado; reative-o para continuar")]
    SpaceArchived,
    #[error("livros só podem ser usados em estudos")]
    NotAStudy,
    #[error("livro não encontrado neste estudo")]
    BookNotFound,
    #[error("as marcações mudaram desde a confirmação")]
    MarksChanged(Marks),
    #[error("marcação não encontrada")]
    AnnotationNotFound,
    #[error("a marcação tem uma nota; confirme para remover as duas")]
    NoteWouldBeLost,
    #[error("a aula não pertence a este estudo")]
    ClassNotFound,
    #[error("realces e sublinhados precisam de um trecho de texto")]
    EmptyQuote,
    #[error("o trecho marcado é longo demais")]
    QuoteTooLong,
    #[error("a marcação foi alterada por outra gravação; recarregue antes de salvar")]
    Conflict,
    #[error("{0}")]
    Epub(#[from] EpubError),
    #[error("{0}")]
    Repository(BookRepositoryError),
    #[error("{0}")]
    Studies(StudySpacesError),
    #[error("{0}")]
    Classes(#[from] StudyClassesError),
    #[error("{0}")]
    Blob(#[from] BlobError),
}

impl From<BookRepositoryError> for ReadingError {
    fn from(error: BookRepositoryError) -> Self {
        match error {
            BookRepositoryError::Conflict => Self::Conflict,
            other => Self::Repository(other),
        }
    }
}

impl From<StudySpacesError> for ReadingError {
    fn from(error: StudySpacesError) -> Self {
        match error {
            StudySpacesError::NotFound => Self::SpaceNotFound,
            other => Self::Studies(other),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NewMark<'a> {
    pub mark: Mark,
    pub anchor: &'a Anchor,
    pub note: Option<&'a str>,
    pub class: Option<ClassId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirmation {
    None,
    DeleteNote,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkedBook {
    pub book: ShelfBook,
    pub marks: Vec<Annotation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassMark {
    pub book: ShelfBook,
    pub mark: Annotation,
}

#[derive(Clone, Copy)]
pub struct Ports<'a> {
    pub repository: &'a dyn BookRepository,
    pub studies: &'a dyn StudySpaces,
    pub classes: &'a dyn StudyClasses,
    pub inspector: &'a dyn EpubInspector,
    pub blobs: &'a dyn BlobStore,
    pub clock: &'a dyn Clock,
    pub ids: &'a dyn IdGenerator,
}

#[derive(Clone, Copy)]
pub struct Reading<'a> {
    ports: Ports<'a>,
}

impl<'a> Reading<'a> {
    pub fn new(ports: Ports<'a>) -> Self {
        Self { ports }
    }

    pub fn add(&self, space: SpaceId, file_name: &str, bytes: &[u8]) -> Result<ShelfBook, ReadingError> {
        self.writable(space)?;
        if bytes.len() > MAX_BOOK_BYTES {
            return Err(EpubError::FileTooLarge.into());
        }
        let info = self.ports.inspector.inspect(bytes)?;
        let added_at = self.now()?;
        // Files go first: a row never points to content that is not stored.
        let sha256 = self.ports.blobs.put(bytes)?;
        let cover = info.cover.map(|cover| {
            let sha256 = self.ports.blobs.put(&cover.bytes)?;
            Ok::<_, BlobError>(Cover {
                sha256,
                kind: cover.kind,
            })
        });
        let book = Book {
            sha256,
            size: bytes.len() as u64,
            title: info.title.and_then(|title| clean(title.as_str(), MAX_TITLE_CHARS)),
            authors: info
                .authors
                .iter()
                .filter_map(|author| clean(author.as_str(), MAX_TITLE_CHARS))
                .take(MAX_AUTHORS)
                .collect(),
            language: info.language.and_then(|language| language_tag(language.as_str())),
            cover: cover.transpose()?,
        };
        let study = StudyBook {
            space,
            book: sha256,
            fallback_title: fallback_title(file_name),
            position: None,
            added_at,
        };
        Ok(self.ports.repository.add(&book, &study)?)
    }

    pub fn shelf(&self, space: SpaceId) -> Result<Vec<ShelfBook>, ReadingError> {
        self.readable(space)?;
        Ok(self.ports.repository.shelf(space)?)
    }

    // Books in shelf order, each with its marks in the order of the text.
    pub fn marked_books(&self, space: SpaceId) -> Result<Vec<MarkedBook>, ReadingError> {
        let mut marked = Vec::new();
        for book in self.shelf(space)? {
            let mut marks = self.ports.repository.annotations(space, book.book.sha256)?;
            marks.sort_by(|one, other| book_order(one.anchor.cfi(), other.anchor.cfi()));
            if !marks.is_empty() {
                marked.push(MarkedBook { book, marks });
            }
        }
        Ok(marked)
    }

    pub fn open(&self, space: SpaceId, book: Sha256) -> Result<ShelfBook, ReadingError> {
        self.readable(space)?;
        self.held(space, book)
    }

    pub fn content(&self, space: SpaceId, book: Sha256) -> Result<Vec<u8>, ReadingError> {
        self.open(space, book)?;
        Ok(self.ports.blobs.get(book)?)
    }

    pub fn cover(&self, space: SpaceId, book: Sha256) -> Result<Option<CoverImage>, ReadingError> {
        let cover = self.open(space, book)?.book.cover;
        let image = cover.map(|cover| {
            let bytes = self.ports.blobs.get(cover.sha256)?;
            Ok::<_, BlobError>(CoverImage {
                kind: cover.kind,
                bytes,
            })
        });
        Ok(image.transpose()?)
    }

    pub fn marks(&self, space: SpaceId, book: Sha256) -> Result<Marks, ReadingError> {
        let annotations = self.annotations(space, book)?;
        Ok(Marks {
            total: annotations.len(),
            notes: annotations.iter().filter(|one| one.note.is_some()).count(),
        })
    }

    // The book file stays: other studies share it and an import may be storing it again.
    pub fn remove_book(&self, space: SpaceId, book: Sha256, confirmed: Marks) -> Result<(), ReadingError> {
        self.writable(space)?;
        self.held(space, book)?;
        match self.ports.repository.remove_book(space, book, confirmed)? {
            BookRemoval::Removed => Ok(()),
            BookRemoval::Changed(now) => Err(ReadingError::MarksChanged(now)),
        }
    }

    pub fn set_position(&self, space: SpaceId, book: Sha256, position: &Cfi) -> Result<(), ReadingError> {
        self.writable(space)?;
        self.held(space, book)?;
        Ok(self.ports.repository.set_position(space, book, position)?)
    }

    pub fn mark(&self, space: SpaceId, book: Sha256, new: NewMark<'_>) -> Result<Annotation, ReadingError> {
        self.writable(space)?;
        self.held(space, book)?;
        quotable(new.mark, new.anchor)?;
        if let Some(class) = new.class {
            self.taught(space, class)?;
        }
        let now = self.now()?;
        let annotation = Annotation {
            id: AnnotationId::from(self.ports.ids.next_id()),
            space,
            book,
            mark: new.mark,
            anchor: new.anchor.clone(),
            note: note(new.note),
            class: new.class,
            created_at: now,
            updated_at: now,
            revision: 1,
        };
        self.ports.repository.insert_annotation(&annotation)?;
        Ok(annotation)
    }

    pub fn annotations(&self, space: SpaceId, book: Sha256) -> Result<Vec<Annotation>, ReadingError> {
        self.open(space, book)?;
        Ok(self.ports.repository.annotations(space, book)?)
    }

    pub fn annotation(&self, space: SpaceId, id: AnnotationId) -> Result<Annotation, ReadingError> {
        self.readable(space)?;
        let found = self.ports.repository.annotation(space, id)?;
        found.ok_or(ReadingError::AnnotationNotFound)
    }

    pub fn restyle(
        &self,
        space: SpaceId,
        id: AnnotationId,
        expected: u64,
        mark: Mark,
    ) -> Result<Annotation, ReadingError> {
        self.edit(space, id, expected, |annotation| {
            quotable(mark, &annotation.anchor)?;
            annotation.mark = mark;
            Ok(())
        })
    }

    pub fn set_note(
        &self,
        space: SpaceId,
        id: AnnotationId,
        expected: u64,
        text: Option<&str>,
    ) -> Result<Annotation, ReadingError> {
        self.edit(space, id, expected, |annotation| {
            annotation.note = note(text);
            Ok(())
        })
    }

    pub fn remove(&self, space: SpaceId, id: AnnotationId, confirmation: Confirmation) -> Result<(), ReadingError> {
        self.writable(space)?;
        self.annotation(space, id)?;
        let with_note = confirmation == Confirmation::DeleteNote;
        match self.ports.repository.remove_annotation(space, id, with_note)? {
            Removal::Removed => Ok(()),
            Removal::KeptForNote => Err(ReadingError::NoteWouldBeLost),
        }
    }

    pub fn assign(&self, space: SpaceId, id: AnnotationId, class: Option<ClassId>) -> Result<Annotation, ReadingError> {
        self.writable(space)?;
        let annotation = self.annotation(space, id)?;
        if let Some(class) = class {
            self.taught(space, class)?;
        }
        self.ports.repository.assign(space, id, class)?;
        Ok(Annotation { class, ..annotation })
    }

    // In the order they were made, whatever the book.
    pub fn class_marks(&self, space: SpaceId, class: ClassId) -> Result<Vec<ClassMark>, ReadingError> {
        let shelf = self.shelf(space)?;
        let marks = self.ports.repository.class_annotations(space, class)?;
        Ok(marks
            .into_iter()
            .filter_map(|mark| {
                let book = shelf.iter().find(|held| held.book.sha256 == mark.book)?.clone();
                Some(ClassMark { book, mark })
            })
            .collect())
    }

    pub fn class_counts(&self, space: SpaceId) -> Result<BTreeMap<ClassId, usize>, ReadingError> {
        let mut counts = BTreeMap::new();
        for held in self.shelf(space)? {
            let marks = self.ports.repository.annotations(space, held.book.sha256)?;
            for class in marks.into_iter().filter_map(|mark| mark.class) {
                *counts.entry(class).or_default() += 1;
            }
        }
        Ok(counts)
    }

    pub fn last_book(&self, space: SpaceId, class: ClassId) -> Result<Option<Sha256>, ReadingError> {
        self.readable(space)?;
        Ok(self.ports.repository.last_book(space, class)?)
    }

    pub fn set_last_book(&self, space: SpaceId, class: ClassId, book: Sha256) -> Result<(), ReadingError> {
        self.writable(space)?;
        self.held(space, book)?;
        self.taught(space, class)?;
        Ok(self.ports.repository.set_last_book(space, class, book)?)
    }

    // The same excerpt may carry several marks: the one with a note wins, then the oldest.
    pub fn resolve(&self, space: SpaceId, source: &SourceRef) -> Result<Option<Annotation>, ReadingError> {
        self.readable(space)?;
        let SourceRef::EpubExcerpt { book, cfi } = source else {
            return Ok(None);
        };
        let annotations = self.ports.repository.annotations(space, *book)?;
        Ok(annotations
            .into_iter()
            .filter(|annotation| annotation.anchor.cfi() == cfi)
            .min_by_key(|annotation| (annotation.note.is_none(), annotation.created_at, annotation.id)))
    }

    fn edit(
        &self,
        space: SpaceId,
        id: AnnotationId,
        expected: u64,
        change: impl FnOnce(&mut Annotation) -> Result<(), ReadingError>,
    ) -> Result<Annotation, ReadingError> {
        self.writable(space)?;
        let old = self.annotation(space, id)?;
        if old.revision != expected {
            return Err(ReadingError::Conflict);
        }
        let mut annotation = old.clone();
        change(&mut annotation)?;
        if annotation == old {
            return Ok(old);
        }
        annotation.updated_at = self.now()?;
        annotation.revision += 1;
        self.ports.repository.update_annotation(&annotation, expected)?;
        Ok(annotation)
    }

    fn taught(&self, space: SpaceId, class: ClassId) -> Result<(), ReadingError> {
        if self.ports.classes.holds(space, class)? {
            Ok(())
        } else {
            Err(ReadingError::ClassNotFound)
        }
    }

    fn held(&self, space: SpaceId, book: Sha256) -> Result<ShelfBook, ReadingError> {
        let found = self.ports.repository.find(space, book)?;
        found.ok_or(ReadingError::BookNotFound)
    }

    fn readable(&self, space: SpaceId) -> Result<SpaceState, ReadingError> {
        match self.ports.studies.state(space)? {
            SpaceState::NotStudy => Err(ReadingError::NotAStudy),
            state => Ok(state),
        }
    }

    fn writable(&self, space: SpaceId) -> Result<(), ReadingError> {
        match self.readable(space)? {
            SpaceState::ArchivedStudy => Err(ReadingError::SpaceArchived),
            _ => Ok(()),
        }
    }

    // Repositories keep whole milliseconds.
    fn now(&self) -> Result<OffsetDateTime, ReadingError> {
        let now = self.ports.clock.now_utc();
        Ok(now
            .replace_nanosecond(now.nanosecond() / 1_000_000 * 1_000_000)
            .unwrap_or(now))
    }
}

fn quotable(mark: Mark, anchor: &Anchor) -> Result<(), ReadingError> {
    if anchor.quote().chars().count() > MAX_QUOTE_CHARS {
        return Err(ReadingError::QuoteTooLong);
    }
    if mark != Mark::Bookmark && anchor.quote().trim().is_empty() {
        return Err(ReadingError::EmptyQuote);
    }
    Ok(())
}

fn note(text: Option<&str>) -> Option<Text> {
    text.filter(|text| !text.trim().is_empty()).map(Text::new)
}

fn clean(text: &str, limit: usize) -> Option<Text> {
    line(text, limit).map(Text::new)
}

fn language_tag(text: &str) -> Option<String> {
    let tag = text.trim();
    let valid = !tag.is_empty() && tag.len() <= 35 && tag.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-');
    valid.then(|| tag.to_owned())
}

fn fallback_title(file_name: &str) -> Text {
    let name = file_name.rsplit(['/', '\\']).next().unwrap_or_default();
    let stem = match name.rsplit_once('.') {
        Some((stem, extension)) if extension.eq_ignore_ascii_case("epub") => stem,
        _ => name,
    };
    clean(stem, MAX_TITLE_CHARS).unwrap_or_else(|| Text::new(UNTITLED))
}
