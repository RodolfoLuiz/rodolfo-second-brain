use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use kernel::{AnnotationId, Cfi, ClassId, Sha256, SpaceId};
use reading::{Anchor, Annotation, Color, Confirmation, Mark, NewMark, ReadingError, SpaceState};

use super::{Action, Ctl, Screen};
use crate::journal::{Subject, reading_code};
use crate::reader::anchors::{Lost, matches, relocate};
use crate::reader::messages::{
    self, CheckMark, Hit, Layout, MarkAction, MarkStyle, PageAnchor, ReaderCommand, ReaderMessage, ShownMark, TocEntry,
};
use crate::reader::note::MarkNote;
use crate::reader::position::Position;
use crate::reader::serve::Access;
use crate::wording::reading_message;

const BRIDGE: &str = include_str!("../reader_bridge.js");
pub const BOOK_TEXT_SIZE: &str = "reader.text_size";
const PAGED: &str = "reader.paged";
const TEXT_WIDTH: &str = "reader.text_width";
const LINE_SPACING: &str = "reader.line_spacing";
pub const WIDTHS: [(u16, &str); 4] = [(560, "Estreita"), (720, "Média"), (900, "Larga"), (1200, "Muito larga")];
pub const SPACINGS: [(u16, &str); 5] = [
    (0, "Do livro"),
    (130, "Compacto"),
    (155, "Normal"),
    (180, "Amplo"),
    (210, "Muito amplo"),
];
const DEFAULT_WIDTH: u16 = 720;
const DEFAULT_TEXT_SIZE: u16 = 100;
const SMALLEST_TEXT: u16 = 70;
const LARGEST_TEXT: u16 = 200;
const TEXT_STEP: u16 = 10;
const NOTE_PAUSE: Duration = Duration::from_millis(700);
const NOTE_RETRY: Duration = Duration::from_secs(2);
pub const MAX_QUERY_CHARS: usize = 200;

pub type SharedAccess = Arc<Mutex<Access>>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Loading,
    Open,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Closed,
    Contents,
    Search,
    Marks,
    Text,
}

#[derive(Clone, Default)]
pub struct Search {
    pub query: String,
    pub sequence: u64,
    pub hits: Vec<(String, Hit)>,
    pub percent: u8,
    pub running: bool,
    pub done: bool,
    pub truncated: bool,
}

#[derive(Clone)]
pub struct Reader {
    pub space: SpaceId,
    pub book: Sha256,
    pub title: String,
    pub read_only: bool,
    pub status: Status,
    pub toc: Vec<TocEntry>,
    pub chapter: String,
    pub fraction: f64,
    page: Option<PageAnchor>,
    pub bookmarks: Vec<AnnotationId>,
    pub annotations: Vec<Annotation>,
    pub places: BTreeMap<AnnotationId, Cfi>,
    pub lost: BTreeMap<AnnotationId, Lost>,
    doubtful: Vec<AnnotationId>,
    locating: usize,
    order: Vec<AnnotationId>,
    pub panel: Panel,
    pub focus: bool,
    pub search: Search,
    pub note: Option<MarkNote>,
    pub note_error: Option<String>,
    note_edited: Instant,
    note_failed_at: Option<Instant>,
    pub confirm_remove: Option<AnnotationId>,
    pub external: Option<String>,
    pub selected: Option<AnnotationId>,
    position: Position,
    start: Option<Cfi>,
}

impl Reader {
    pub fn annotation(&self, id: AnnotationId) -> Option<&Annotation> {
        self.annotations.iter().find(|annotation| annotation.id == id)
    }

    // Book order for the marks with a place, then the others, oldest first.
    pub fn listed(&self) -> Vec<Annotation> {
        let rank = |annotation: &Annotation| self.order.iter().position(|id| *id == annotation.id);
        let mut listed = self.annotations.clone();
        listed.sort_by_key(|annotation| {
            let lost = self.lost.contains_key(&annotation.id);
            (
                lost,
                rank(annotation).unwrap_or(usize::MAX),
                annotation.created_at,
                annotation.id,
            )
        });
        listed
    }

    fn shown(&self) -> Vec<ShownMark> {
        self.annotations
            .iter()
            .filter_map(|annotation| {
                Some(ShownMark {
                    id: annotation.id.to_string(),
                    cfi: self.places.get(&annotation.id)?.as_str().to_owned(),
                    style: style_of(annotation.mark),
                    note: annotation.note.is_some(),
                })
            })
            .collect()
    }
}

pub fn style_of(mark: Mark) -> MarkStyle {
    match mark {
        Mark::Highlight(Color::Yellow) => MarkStyle::Yellow,
        Mark::Highlight(Color::Green) => MarkStyle::Green,
        Mark::Highlight(Color::Blue) => MarkStyle::Blue,
        Mark::Highlight(Color::Pink) => MarkStyle::Pink,
        Mark::Underline => MarkStyle::Underline,
        Mark::Bookmark => MarkStyle::Bookmark,
    }
}

fn mark_of(style: MarkStyle) -> Mark {
    match style {
        MarkStyle::Yellow => Mark::Highlight(Color::Yellow),
        MarkStyle::Green => Mark::Highlight(Color::Green),
        MarkStyle::Blue => Mark::Highlight(Color::Blue),
        MarkStyle::Pink => Mark::Highlight(Color::Pink),
        MarkStyle::Underline => Mark::Underline,
        MarkStyle::Bookmark => Mark::Bookmark,
    }
}

fn anchor_of(page: &PageAnchor) -> Option<Anchor> {
    let cfi = page.cfi.parse().ok()?;
    Some(Anchor::new(cfi, &page.quote, &page.before, &page.after, &page.chapter))
}

impl Ctl {
    pub fn reader(self) -> Option<Reader> {
        (self.reader)()
    }

    fn peek_reader<T>(self, read: impl FnOnce(&Reader) -> T) -> Option<T> {
        self.reader.peek().as_ref().map(read)
    }

    fn with_reader<T>(mut self, change: impl FnOnce(&mut Reader) -> T) -> Option<T> {
        self.reader.write().as_mut().map(change)
    }

    // What the reader origin may read follows the screen.
    pub(crate) fn grant(self, screen: Screen) {
        let access = match screen {
            Screen::Library(space) => Access {
                library: Some(space),
                book: None,
            },
            Screen::Book(space, book) | Screen::Beside { space, book, .. } => Access {
                library: Some(space),
                book: Some(book),
            },
            _ => Access::default(),
        };
        *self.access.read().lock().unwrap_or_else(PoisonError::into_inner) = access;
    }

    fn reading_failed<T>(self, operation: &'static str, outcome: Result<T, ReadingError>) -> Option<T> {
        match outcome {
            Ok(value) => Some(value),
            Err(error) => {
                let space = self.peek_reader(|reader| reader.space);
                let subject = space.map_or(Subject::App, Subject::Space);
                self.services().journal.record(operation, subject, reading_code(&error));
                self.warn(reading_message(&error));
                None
            }
        }
    }

    pub(crate) fn load_book(mut self, space: SpaceId, book: Sha256) -> bool {
        let services = self.services();
        let reading = services.library.reading();
        let outcome = reading.open(space, book).and_then(|held| {
            let annotations = reading.annotations(space, book)?;
            let state = services.library.studies.state(space)?;
            Ok((held, annotations, state))
        });
        let (held, annotations, state) = match outcome {
            Ok(found) => found,
            Err(error) => {
                services
                    .journal
                    .record("book.open", Subject::Space(space), reading_code(&error));
                self.warn(reading_message(&error));
                return false;
            }
        };
        *self.opened.write() += 1;
        self.reader.set(Some(Reader {
            space,
            book,
            title: held.title().as_str().to_owned(),
            read_only: state != SpaceState::ActiveStudy,
            status: Status::Loading,
            toc: Vec::new(),
            chapter: String::new(),
            fraction: 0.0,
            page: None,
            bookmarks: Vec::new(),
            annotations,
            places: BTreeMap::new(),
            lost: BTreeMap::new(),
            doubtful: Vec::new(),
            locating: 0,
            order: Vec::new(),
            panel: Panel::Closed,
            focus: false,
            search: Search::default(),
            note: None,
            note_error: None,
            note_edited: Instant::now(),
            note_failed_at: None,
            confirm_remove: None,
            external: None,
            selected: None,
            position: Position::saved(held.study.position.clone()),
            start: held.study.position,
        }));
        true
    }

    pub(super) fn open_book(self) -> Option<(SpaceId, Sha256)> {
        self.peek_reader(|reader| (reader.space, reader.book))
    }

    pub(super) fn follow_jump(self) {
        let mut jump = self.jump;
        if let Some(target) = jump.take() {
            self.go_to_excerpt(target);
        }
    }

    pub(super) fn assign(self, space: SpaceId, id: AnnotationId, class: Option<ClassId>) {
        let outcome = self.services().library.reading().assign(space, id, class);
        if let Some(annotation) = self.reading_failed("mark.assign", outcome) {
            self.replace(annotation);
            self.changed();
        }
    }

    // Only a mark without a class joins the one that is open.
    fn join_class(self, id: AnnotationId) {
        let free = self.peek_reader(|reader| {
            let found = reader.annotation(id).filter(|one| one.class.is_none());
            found.map(|_| reader.space)
        });
        if let (Some(class), Some(Some(space))) = (self.open_class(), free) {
            self.assign(space, id, Some(class));
        }
    }

    pub(crate) fn unload_reader(mut self) {
        if let Some(bridge) = self.reader_bridge.replace(None)
            && bridge.send(serde_json::json!({ "type": "close" })).is_err()
        {
            self.services().journal.record("reader.send", Subject::App, "closed");
        }
        if self.reader.peek().is_some() {
            self.reader.set(None);
        }
    }

    pub fn connect_reader(mut self) {
        let mut bridge = document::eval(BRIDGE);
        self.reader_bridge.set(Some(bridge));
        spawn_forever(async move {
            while let Ok(value) = bridge.recv::<serde_json::Value>().await {
                match messages::parse(value) {
                    Ok(message) => self.receive_reader(message),
                    Err(_) => self
                        .services()
                        .journal
                        .record("reader.message", Subject::App, "invalid"),
                }
            }
        });
    }

    fn send_reader(self, command: ReaderCommand) {
        let bridge = *self.reader_bridge.peek();
        if let Some(bridge) = bridge
            && bridge.send(command).is_err()
        {
            self.services().journal.record("reader.send", Subject::App, "closed");
        }
    }

    fn book_id(self) -> Option<String> {
        self.peek_reader(|reader| reader.book.to_string())
    }

    fn command(self, build: impl FnOnce(String) -> ReaderCommand) {
        if let Some(book_id) = self.book_id() {
            self.send_reader(build(book_id));
        }
    }

    fn receive_reader(self, message: ReaderMessage) {
        let open = self.book_id();
        if message.book_id().is_some_and(|id| open.as_deref() != Some(id)) || open.is_none() {
            return;
        }
        match message {
            ReaderMessage::Ready {} => self.start_reading(),
            ReaderMessage::Opened { toc, .. } => {
                self.with_reader(|reader| {
                    reader.status = Status::Open;
                    reader.toc = toc;
                });
                self.check_marks();
                if self.editor.peek().is_none() || !self.note_beside() {
                    self.focus_book();
                }
                self.follow_jump();
            }
            ReaderMessage::OpenFailed { .. } => {
                self.with_reader(|reader| reader.status = Status::Failed);
                let space = self.peek_reader(|reader| reader.space);
                let subject = space.map_or(Subject::App, Subject::Space);
                self.services().journal.record("book.display", subject, "failed");
            }
            ReaderMessage::Relocated {
                page,
                fraction,
                moved,
                bookmarks,
                ..
            } => {
                self.with_reader(|reader| {
                    reader.chapter.clone_from(&page.chapter);
                    reader.fraction = fraction;
                    reader.bookmarks = bookmarks.iter().filter_map(|id| id.parse().ok()).collect();
                    if moved
                        && !reader.read_only
                        && let Ok(cfi) = page.cfi.parse()
                    {
                        reader.position.moved(cfi, Instant::now());
                    }
                    reader.page = Some(page);
                });
            }
            ReaderMessage::Checked { marks, .. } => {
                let texts: BTreeMap<String, Option<String>> =
                    marks.into_iter().map(|mark| (mark.id, mark.text)).collect();
                let doubtful = self
                    .with_reader(|reader| {
                        for annotation in &reader.annotations {
                            let text = texts.get(&annotation.id.to_string()).and_then(Option::as_deref);
                            if matches(&annotation.anchor, annotation.mark, text) {
                                reader.places.insert(annotation.id, annotation.anchor.cfi().clone());
                            } else {
                                reader.doubtful.push(annotation.id);
                            }
                        }
                        reader.doubtful.len()
                    })
                    .unwrap_or_default();
                if doubtful == 0 {
                    self.show_marks();
                } else {
                    self.command(|book_id| ReaderCommand::SectionTexts { book_id });
                }
            }
            ReaderMessage::Sections { texts, .. } => self.find_again(&texts),
            ReaderMessage::Located { id, cfi, .. } => {
                let Ok(id) = id.parse::<AnnotationId>() else {
                    return;
                };
                let waiting = self.with_reader(|reader| {
                    match cfi.and_then(|cfi| cfi.parse().ok()) {
                        Some(cfi) => {
                            reader.places.insert(id, cfi);
                        }
                        None => {
                            reader.lost.insert(id, Lost::Missing);
                        }
                    }
                    reader.locating = reader.locating.saturating_sub(1);
                    reader.locating
                });
                if waiting == Some(0) {
                    self.show_marks();
                }
            }
            ReaderMessage::Ordered { ids, .. } => {
                self.with_reader(|reader| reader.order = ids.iter().filter_map(|id| id.parse().ok()).collect());
            }
            ReaderMessage::Mark {
                anchor, style, note, ..
            } => {
                if let Some(anchor) = anchor_of(&anchor) {
                    self.mark_passage(&anchor, mark_of(style), note);
                }
            }
            ReaderMessage::MarkCommand { id, action, .. } => {
                if let Ok(id) = id.parse() {
                    self.apply(id, action);
                }
            }
            ReaderMessage::SearchResults {
                sequence,
                chapter,
                hits,
                ..
            } => {
                self.with_reader(|reader| {
                    if reader.search.sequence == sequence && reader.search.running {
                        let found = hits.into_iter().map(|hit| (chapter.clone(), hit));
                        reader.search.hits.extend(found);
                    }
                });
            }
            ReaderMessage::SearchProgress { sequence, percent, .. } => {
                self.with_reader(|reader| {
                    if reader.search.sequence == sequence {
                        reader.search.percent = percent;
                    }
                });
            }
            ReaderMessage::SearchDone {
                sequence, truncated, ..
            } => {
                self.with_reader(|reader| {
                    if reader.search.sequence == sequence && reader.search.running {
                        reader.search.running = false;
                        reader.search.done = true;
                        reader.search.truncated = truncated;
                    }
                });
            }
            ReaderMessage::External { url, .. } => {
                self.with_reader(|reader| reader.external = Some(url));
            }
            ReaderMessage::Key { key, ctrl, .. } => {
                if ctrl || ["f1", "f6", "f11"].contains(&key.as_str()) || key == "escape" {
                    self.shortcut(&key);
                } else {
                    self.reader_key(&key);
                }
            }
        }
    }

    fn start_reading(self) {
        let size = self.book_text_size();
        let Some((book_id, position, read_only)) = self.peek_reader(|reader| {
            let position = reader.position.flush().or_else(|| reader.start.clone());
            (reader.book.to_string(), position, reader.read_only)
        }) else {
            return;
        };
        self.send_reader(ReaderCommand::Open {
            url: format!("{}/livro/{book_id}", crate::reader::serve::ORIGIN),
            book_id,
            position: position.map(|cfi| cfi.as_str().to_owned()),
            text_size: size,
            layout: self.book_layout(),
            read_only,
        });
    }

    fn check_marks(self) {
        let marks = self
            .peek_reader(|reader| {
                let check = |annotation: &Annotation| CheckMark {
                    id: annotation.id.to_string(),
                    cfi: annotation.anchor.cfi().as_str().to_owned(),
                };
                reader.annotations.iter().map(check).collect::<Vec<_>>()
            })
            .unwrap_or_default();
        self.command(|book_id| ReaderCommand::Check { book_id, marks });
    }

    fn find_again(self, texts: &[String]) {
        let found = self
            .with_reader(|reader| {
                let mut found = Vec::new();
                for id in std::mem::take(&mut reader.doubtful) {
                    let Some(annotation) = reader.annotations.iter().find(|one| one.id == id) else {
                        continue;
                    };
                    match relocate(&annotation.anchor, texts) {
                        Ok(passage) => found.push((id, passage)),
                        Err(lost) => {
                            reader.lost.insert(id, lost);
                        }
                    }
                }
                reader.locating = found.len();
                found
            })
            .unwrap_or_default();
        if found.is_empty() {
            self.show_marks();
        }
        for (id, (section, start, end)) in found {
            self.command(|book_id| ReaderCommand::Locate {
                book_id,
                id: id.to_string(),
                section,
                start,
                end,
            });
        }
    }

    fn show_marks(self) {
        let Some(marks) = self.peek_reader(Reader::shown) else {
            return;
        };
        self.command(|book_id| ReaderCommand::ShowMarks { book_id, marks });
    }

    fn writable(self) -> Option<(SpaceId, Sha256)> {
        self.peek_reader(|reader| (!reader.read_only).then_some((reader.space, reader.book)))
            .flatten()
    }

    fn mark_passage(self, anchor: &Anchor, mark: Mark, note: bool) {
        let Some((space, book)) = self.writable() else {
            return;
        };
        let existing = self
            .peek_reader(|reader| {
                let same =
                    |one: &&Annotation| one.mark != Mark::Bookmark && reader.places.get(&one.id) == Some(anchor.cfi());
                reader.annotations.iter().find(same).map(|one| one.id)
            })
            .flatten();
        if let Some(id) = existing {
            if note {
                self.open_mark_note(id);
            } else {
                self.restyle(id, mark);
                self.join_class(id);
            }
            return;
        }
        let new = NewMark {
            mark,
            anchor,
            note: None,
            class: self.open_class(),
        };
        let outcome = self.services().library.reading().mark(space, book, new);
        let Some(annotation) = self.reading_failed("mark.create", outcome) else {
            return;
        };
        let id = annotation.id;
        self.with_reader(|reader| {
            reader.places.insert(id, annotation.anchor.cfi().clone());
            reader.annotations.push(annotation);
        });
        self.show_marks();
        self.changed();
        if note {
            self.open_mark_note(id);
        }
    }

    pub fn apply(self, id: AnnotationId, action: MarkAction) {
        match action {
            MarkAction::Yellow => self.restyle(id, Mark::Highlight(Color::Yellow)),
            MarkAction::Green => self.restyle(id, Mark::Highlight(Color::Green)),
            MarkAction::Blue => self.restyle(id, Mark::Highlight(Color::Blue)),
            MarkAction::Pink => self.restyle(id, Mark::Highlight(Color::Pink)),
            MarkAction::Underline => self.restyle(id, Mark::Underline),
            MarkAction::Note => self.open_mark_note(id),
            MarkAction::Remove => self.ask_to_remove(id),
        }
    }

    fn replace(self, annotation: Annotation) {
        self.with_reader(|reader| {
            if let Some(note) = reader.note.as_mut().filter(|note| note.id == annotation.id) {
                note.accept(&annotation);
            }
            if let Some(held) = reader.annotations.iter_mut().find(|one| one.id == annotation.id) {
                *held = annotation;
            }
        });
    }

    pub fn restyle(self, id: AnnotationId, mark: Mark) {
        let Some((space, _)) = self.writable() else {
            return;
        };
        let Some(Some(revision)) = self.peek_reader(|reader| reader.annotation(id).map(|one| one.revision)) else {
            return;
        };
        let outcome = self.services().library.reading().restyle(space, id, revision, mark);
        if let Some(annotation) = self.reading_failed("mark.restyle", outcome) {
            self.replace(annotation);
            self.show_marks();
            self.changed();
        }
    }

    pub fn ask_to_remove(self, id: AnnotationId) {
        if self.writable().is_none() || !self.save_reading() {
            return;
        }
        match self.peek_reader(|reader| reader.annotation(id).map(|one| one.note.is_some())) {
            Some(Some(true)) => {
                self.with_reader(|reader| reader.confirm_remove = Some(id));
            }
            Some(Some(false)) => self.remove_mark(id, Confirmation::None),
            _ => {}
        }
    }

    pub fn remove_mark(self, id: AnnotationId, confirmation: Confirmation) {
        let Some((space, _)) = self.writable() else {
            return;
        };
        let outcome = self.services().library.reading().remove(space, id, confirmation);
        if self.reading_failed("mark.remove", outcome).is_none() {
            return;
        }
        self.with_reader(|reader| {
            reader.annotations.retain(|one| one.id != id);
            reader.places.remove(&id);
            reader.lost.remove(&id);
            reader.confirm_remove = None;
            if reader.note.as_ref().is_some_and(|note| note.id == id) {
                reader.note = None;
                reader.note_error = None;
            }
        });
        self.show_marks();
        self.changed();
    }

    pub fn keep_mark(self) {
        self.with_reader(|reader| reader.confirm_remove = None);
    }

    pub fn toggle_bookmark(self) {
        if self.writable().is_none() {
            return;
        }
        let Some((here, page)) = self.peek_reader(|reader| (reader.bookmarks.clone(), reader.page.clone())) else {
            return;
        };
        if let Some(&id) = here.first() {
            self.ask_to_remove(id);
        } else if let Some(anchor) = page.as_ref().and_then(anchor_of) {
            let Some((space, book)) = self.writable() else {
                return;
            };
            let new = NewMark {
                mark: Mark::Bookmark,
                anchor: &anchor,
                note: None,
                class: self.open_class(),
            };
            let outcome = self.services().library.reading().mark(space, book, new);
            if let Some(annotation) = self.reading_failed("mark.create", outcome) {
                self.with_reader(|reader| {
                    reader.places.insert(annotation.id, annotation.anchor.cfi().clone());
                    reader.annotations.push(annotation);
                });
                self.show_marks();
                self.changed();
            }
        }
    }

    pub fn open_mark_note(self, id: AnnotationId) {
        if self.writable().is_none() || !self.save_reading() {
            return;
        }
        self.with_reader(|reader| {
            let Some(annotation) = reader.annotations.iter().find(|one| one.id == id) else {
                return;
            };
            reader.note = Some(MarkNote::open(annotation));
            reader.note_error = None;
            reader.note_failed_at = None;
            reader.selected = Some(id);
            reader.panel = Panel::Marks;
        });
    }

    pub fn edit_mark_note(self, text: String) {
        self.with_reader(|reader| {
            if let Some(note) = reader.note.as_mut() {
                note.text = text;
                reader.note_edited = Instant::now();
                reader.note_failed_at = None;
            }
        });
    }

    pub fn close_mark_note(self) {
        if self.save_reading() {
            self.with_reader(|reader| reader.note = None);
            self.focus_book();
        }
    }

    fn after_note(self, note: MarkNote, outcome: Result<(), ReadingError>) -> bool {
        let Some(space) = self.peek_reader(|reader| reader.space) else {
            return true;
        };
        let stored = self.services().library.reading().annotation(space, note.id).ok();
        let succeeded = outcome.is_ok();
        let error = outcome.as_ref().err().map(reading_message);
        if let Err(error) = &outcome {
            self.services()
                .journal
                .record("mark.note", Subject::Space(space), reading_code(error));
        }
        let had_note = self
            .peek_reader(|reader| reader.annotation(note.id).is_some_and(|one| one.note.is_some()))
            .unwrap_or_default();
        self.with_reader(|reader| {
            reader.note_error = error;
            reader.note_failed_at = (!succeeded).then(Instant::now);
            reader.note = Some(note);
        });
        if let Some(annotation) = stored.filter(|_| succeeded) {
            let (id, has_note) = (annotation.id, annotation.note.is_some());
            self.replace(annotation);
            self.join_class(id);
            self.changed();
            if has_note != had_note {
                self.show_marks();
            }
        }
        succeeded
    }

    // The note holds the way out when it cannot be written; the position never does.
    pub(crate) fn save_reading(self) -> bool {
        self.write_position(true);
        let Some((space, Some(mut note))) = self.peek_reader(|reader| (reader.space, reader.note.clone())) else {
            return true;
        };
        if !note.is_dirty() {
            return true;
        }
        let outcome = note.save(&self.services().library.reading(), space);
        self.after_note(note, outcome)
    }

    pub fn merge_note(self) {
        let Some((space, Some(mut note))) = self.peek_reader(|reader| (reader.space, reader.note.clone())) else {
            return;
        };
        let outcome = note.merge(&self.services().library.reading(), space);
        self.after_note(note, outcome);
    }

    fn write_position(self, flush: bool) {
        let Some((space, book, cfi)) = self
            .peek_reader(|reader| {
                let cfi = if flush {
                    reader.position.flush()
                } else {
                    reader.position.due(Instant::now())
                };
                cfi.map(|cfi| (reader.space, reader.book, cfi))
            })
            .flatten()
        else {
            return;
        };
        match self.services().library.reading().set_position(space, book, &cfi) {
            Ok(()) => {
                self.with_reader(|reader| reader.position.written(cfi));
            }
            Err(error) => {
                self.services()
                    .journal
                    .record("book.position", Subject::Space(space), reading_code(&error));
                self.with_reader(|reader| reader.position.moved(cfi, Instant::now()));
            }
        }
    }

    pub(crate) fn tick_reader(self) {
        if self.reader.peek().is_none() {
            return;
        }
        self.write_position(false);
        let due = self.peek_reader(|reader| {
            reader.note.as_ref().is_some_and(|note| {
                note.is_dirty()
                    && !note.conflict
                    && reader.note_edited.elapsed() >= NOTE_PAUSE
                    && reader.note_failed_at.is_none_or(|at| at.elapsed() >= NOTE_RETRY)
            })
        });
        if due == Some(true) {
            self.save_reading();
        }
    }

    pub fn focus_book(self) {
        self.command(|book_id| ReaderCommand::Focus { book_id });
    }

    pub fn turn(self, forward: bool) {
        self.command(|book_id| ReaderCommand::Turn { book_id, forward });
    }

    pub fn go_to_entry(self, target: String) {
        self.command(|book_id| ReaderCommand::GoTo {
            book_id,
            target,
            select: false,
        });
        self.focus_book();
    }

    pub fn go_to_excerpt(self, target: String) {
        self.command(|book_id| ReaderCommand::GoTo {
            book_id,
            target,
            select: true,
        });
        self.focus_book();
    }

    pub fn go_to_mark(self, id: AnnotationId) {
        let target = self.peek_reader(|reader| reader.places.get(&id).map(|cfi| cfi.as_str().to_owned()));
        self.with_reader(|reader| reader.selected = Some(id));
        if let Some(Some(target)) = target {
            self.go_to_excerpt(target);
        }
    }

    pub fn toggle_panel(self, panel: Panel) {
        let Some(current) = self.peek_reader(|reader| reader.panel) else {
            return;
        };
        if current == panel {
            self.close_panel();
        } else if self.save_reading() {
            if current == Panel::Search {
                self.clear_search();
            }
            self.with_reader(|reader| {
                reader.panel = panel;
                reader.note = None;
            });
        }
    }

    pub fn open_search(self) {
        if self
            .peek_reader(|reader| reader.panel)
            .is_some_and(|panel| panel != Panel::Search)
        {
            self.toggle_panel(Panel::Search);
        }
    }

    pub fn close_panel(self) {
        if !self.save_reading() {
            return;
        }
        if self.peek_reader(|reader| reader.panel) == Some(Panel::Search) {
            self.clear_search();
        }
        self.with_reader(|reader| {
            reader.panel = Panel::Closed;
            reader.note = None;
        });
        self.focus_book();
    }

    pub fn focus_mode(self) -> bool {
        (self.reader)().is_some_and(|reader| reader.focus)
    }

    pub fn toggle_focus_mode(self) {
        if self.leave_focus_mode() || !self.save_reading() {
            return;
        }
        if self.peek_reader(|reader| reader.panel) == Some(Panel::Search) {
            self.clear_search();
        }
        self.with_reader(|reader| {
            reader.panel = Panel::Closed;
            reader.note = None;
            reader.focus = true;
        });
        self.focus_book();
    }

    pub(crate) fn leave_focus_mode(self) -> bool {
        if self.peek_reader(|reader| reader.focus) != Some(true) {
            return false;
        }
        self.with_reader(|reader| reader.focus = false);
        self.focus_book();
        true
    }

    pub fn close_external(self) {
        self.with_reader(|reader| reader.external = None);
        self.focus_book();
    }

    pub fn open_external(self) {
        let url = self.with_reader(|reader| reader.external.take()).flatten();
        if let Some(url) = url
            && webbrowser::open(&url).is_err()
        {
            self.warn("Não foi possível abrir o endereço no navegador.");
        }
    }

    // Escape undoes one layer at a time before leaving the book.
    pub(crate) fn close_reader_layer(self) -> bool {
        let Some((external, confirm, note, panel)) = self.peek_reader(|reader| {
            (
                reader.external.is_some(),
                reader.confirm_remove.is_some(),
                reader.note.is_some(),
                reader.panel,
            )
        }) else {
            return false;
        };
        if external {
            self.close_external();
        } else if confirm {
            self.keep_mark();
        } else if note {
            self.close_mark_note();
        } else if panel != Panel::Closed {
            self.close_panel();
        } else {
            return false;
        }
        true
    }

    pub fn search_book(self, query: &str) {
        let query: String = query.trim().chars().take(MAX_QUERY_CHARS).collect();
        if query.is_empty() {
            return;
        }
        let sequence = self.with_reader(|reader| {
            let sequence = reader.search.sequence + 1;
            reader.search = Search {
                query: query.clone(),
                sequence,
                running: true,
                ..Search::default()
            };
            sequence
        });
        if let Some(sequence) = sequence {
            self.command(|book_id| ReaderCommand::Search {
                book_id,
                query,
                sequence,
            });
        }
    }

    pub fn cancel_search(self) {
        self.with_reader(|reader| reader.search.running = false);
        self.command(|book_id| ReaderCommand::CancelSearch { book_id });
    }

    fn clear_search(self) {
        self.with_reader(|reader| {
            reader.search = Search {
                sequence: reader.search.sequence,
                ..Search::default()
            };
        });
        self.command(|book_id| ReaderCommand::ClearSearch { book_id });
    }

    pub fn book_text_size(self) -> u16 {
        let stored = self.services().settings.get(BOOK_TEXT_SIZE).ok().flatten();
        let size = stored.and_then(|text| text.parse().ok()).unwrap_or(DEFAULT_TEXT_SIZE);
        size.clamp(SMALLEST_TEXT, LARGEST_TEXT)
    }

    pub fn change_book_text_size(self, larger: bool) {
        let current = self.book_text_size();
        let size = if larger {
            current + TEXT_STEP
        } else {
            current - TEXT_STEP
        };
        let percent = size.clamp(SMALLEST_TEXT, LARGEST_TEXT);
        if self
            .services()
            .settings
            .set(BOOK_TEXT_SIZE, &percent.to_string())
            .is_err()
        {
            self.services().journal.record("settings.save", Subject::App, "storage");
            self.warn("Não foi possível salvar a configuração.");
        }
        self.command(|book_id| ReaderCommand::SetTextSize { book_id, percent });
        self.with_reader(|_| ());
    }

    pub fn book_layout(self) -> Layout {
        let stored = |key: &str| self.services().settings.get(key).ok().flatten();
        let one_of = |key: &str, known: &[(u16, &str)], default: u16| {
            let value = stored(key).and_then(|text| text.parse().ok());
            value
                .filter(|value| known.iter().any(|(one, _)| one == value))
                .unwrap_or(default)
        };
        Layout {
            scrolled: stored(PAGED).as_deref() != Some("true"),
            width: one_of(TEXT_WIDTH, &WIDTHS, DEFAULT_WIDTH),
            spacing: one_of(LINE_SPACING, &SPACINGS, 0),
        }
    }

    pub fn set_book_layout(self, layout: Layout) {
        let settings = &self.services().settings;
        let saved = settings
            .set(PAGED, &(!layout.scrolled).to_string())
            .and_then(|()| settings.set(TEXT_WIDTH, &layout.width.to_string()))
            .and_then(|()| settings.set(LINE_SPACING, &layout.spacing.to_string()));
        if saved.is_err() {
            self.services().journal.record("settings.save", Subject::App, "storage");
            self.warn("Não foi possível salvar a configuração.");
        }
        self.command(|book_id| ReaderCommand::SetLayout { book_id, layout });
        self.with_reader(|_| ());
    }

    pub fn reader_key(self, key: &str) {
        match key {
            "t" => self.toggle_panel(Panel::Contents),
            "m" => self.toggle_panel(Panel::Marks),
            "/" => self.toggle_panel(Panel::Search),
            "b" => self.toggle_bookmark(),
            "+" | "=" => self.change_book_text_size(true),
            "-" => self.change_book_text_size(false),
            "arrowright" | "pagedown" | " " => self.turn(true),
            "arrowleft" | "pageup" => self.turn(false),
            _ => {}
        }
    }

    pub fn leave_book(self, space: SpaceId) {
        self.request(Action::Go(Screen::Library(space)));
    }
}
