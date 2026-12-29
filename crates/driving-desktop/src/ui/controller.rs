use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use cards::Scope;
use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use dioxus_desktop::{WindowCloseBehaviour, window};
use kernel::{ClassId, NoteId, Sha256, SpaceId};
use notes::{Note, NoteError, Title};
use spaces::{SpaceError, SpaceKind};
use sync::ProviderStatus;

use super::backup::Reverting;
use super::beside::{Picking, Side};
use super::cards::CardForm;
use super::drafts::{DraftForm, Preview};
use super::evaluation::EvaluationState;
use super::reading::{Reader, SharedAccess};
use super::review::Session;
use super::search::SearchState;
use super::shelf::{Importing, Removing};
use super::sync::SyncState;
use crate::draft::Draft;
use crate::frame::Shown;
use crate::journal::{Subject, note_code, space_code};
use crate::messages::{self, FrameMessage, HostMessage, ViewMode};
use crate::relations::Item;
use crate::services::Services;
use crate::wording::{note_message, sentence, space_message};

const BRIDGE: &str = include_str!("../bridge.js");
const TITLE_PAUSE: Duration = Duration::from_millis(700);
const RETRY: Duration = Duration::from_secs(2);
const FLUSH_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone)]
pub struct Handle(pub Rc<Services>);

impl PartialEq for Handle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Studies,
    Projects,
    Review,
    Search,
    // Of the item in `related`.
    Relations,
    Evaluation,
    Settings,
    Backup,
    Space(SpaceId),
    Note(NoteId),
    Library(SpaceId),
    Book(SpaceId, Sha256),
    Cards(SpaceId),
    Stats(SpaceId),
    Memory(SpaceId),
    Session(Scope),
    Sync(SpaceId),
    Drafts(SpaceId),
    Calendar,
    Classes(SpaceId),
    Beside {
        space: SpaceId,
        book: Sha256,
        class: ClassId,
    },
}

impl Screen {
    pub fn book(self) -> Option<(SpaceId, Sha256)> {
        match self {
            Self::Book(space, book) | Self::Beside { space, book, .. } => Some((space, book)),
            _ => None,
        }
    }

    pub fn shows_note(self) -> bool {
        matches!(self, Self::Note(_) | Self::Beside { .. })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Action {
    Go(Screen),
    Close,
    Save,
    Trash,
    SaveTemplate,
    FollowLink(String),
    Resolve { overwrite: bool },
}

#[derive(Clone, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub failure: bool,
}

#[derive(Clone, PartialEq)]
pub struct Editor {
    pub draft: Draft,
    pub mode: ViewMode,
    pub error: Option<String>,
    edited_at: Instant,
    failed_at: Option<Instant>,
    held: bool,
}

impl Editor {
    fn touch(&mut self) {
        self.edited_at = Instant::now();
        self.failed_at = None;
        self.held = false;
    }
}

#[derive(Clone, Copy)]
pub struct Ctl {
    services: CopyValue<Rc<Services>>,
    pub(super) shown: CopyValue<Rc<Cell<Option<Shown>>>>,
    pub(super) session: Signal<Option<Session>>,
    pub(super) card_form: Signal<CardForm>,
    pub(super) present: Signal<bool>,
    pub(super) provider: Signal<Option<ProviderStatus>>,
    pub(super) sync: Signal<SyncState>,
    pub(super) search: Signal<SearchState>,
    pub(super) related: Signal<Option<Item>>,
    pub(super) evaluation: Signal<EvaluationState>,
    pub(super) draft_form: Signal<DraftForm>,
    pub(super) preview: Signal<Option<Preview>>,
    pub(super) jump: Signal<Option<String>>,
    pub(super) retention_choice: Signal<Option<f64>>,
    pub(super) side: Signal<Side>,
    pub(super) menu: Signal<bool>,
    pub(super) split: Signal<Option<f64>>,
    pub(super) dragging: Signal<bool>,
    pub(super) picking: Signal<Option<Picking>>,
    // Grows with each book loaded, so that every one gets a frame of its own.
    pub(super) opened: Signal<u64>,
    pub(super) screen: Signal<Screen>,
    pub(super) module: Signal<Screen>,
    pub(super) editor: Signal<Option<Editor>>,
    leaving: Signal<Option<(u64, Action)>>,
    blocked: Signal<Option<(Action, String)>>,
    notice: Signal<Option<Notice>>,
    data: Signal<u64>,
    pub(super) quick: Signal<Option<SpaceId>>,
    bridge: Signal<Option<document::Eval>>,
    ready: Signal<bool>,
    sequence: Signal<u64>,
    text_size: Signal<u8>,
    new_note: Signal<Option<Rc<MountedData>>>,
    pub(crate) access: CopyValue<SharedAccess>,
    pub(crate) reader: Signal<Option<Reader>>,
    pub(crate) reader_bridge: Signal<Option<document::Eval>>,
    pub(crate) importing: Signal<Option<Importing>>,
    pub(crate) removing: Signal<Option<Removing>>,
    pub(super) reverting: Signal<Option<Reverting>>,
}

pub fn focus(event: MountedEvent) {
    let element = event.data();
    spawn_forever(async move {
        let _ = element.set_focus(true).await;
    });
}

impl Ctl {
    pub fn new(services: Rc<Services>, shown: Rc<Cell<Option<Shown>>>, access: SharedAccess) -> Self {
        let text_size = services.settings.get(super::TEXT_SIZE).ok().flatten();
        let text_size = text_size.and_then(|text| text.parse().ok()).unwrap_or(15);
        if let Err(error) = services.notes().purge_expired() {
            services.journal.record("note.purge", Subject::App, note_code(&error));
        }
        Self {
            services: CopyValue::new(services),
            shown: CopyValue::new(shown),
            session: Signal::new(None),
            card_form: Signal::new(CardForm::default()),
            present: Signal::new(true),
            provider: Signal::new(None),
            sync: Signal::new(SyncState::default()),
            search: Signal::new(SearchState::default()),
            related: Signal::new(None),
            evaluation: Signal::new(EvaluationState::default()),
            draft_form: Signal::new(DraftForm::default()),
            preview: Signal::new(None),
            jump: Signal::new(None),
            retention_choice: Signal::new(None),
            side: Signal::new(Side::default()),
            menu: Signal::new(false),
            split: Signal::new(None),
            dragging: Signal::new(false),
            picking: Signal::new(None),
            opened: Signal::new(0),
            screen: Signal::new(Screen::Studies),
            module: Signal::new(Screen::Studies),
            editor: Signal::new(None),
            leaving: Signal::new(None),
            blocked: Signal::new(None),
            notice: Signal::new(None),
            data: Signal::new(0),
            quick: Signal::new(None),
            bridge: Signal::new(None),
            ready: Signal::new(false),
            sequence: Signal::new(0),
            text_size: Signal::new(text_size),
            new_note: Signal::new(None),
            access: CopyValue::new(access),
            reader: Signal::new(None),
            reader_bridge: Signal::new(None),
            importing: Signal::new(None),
            removing: Signal::new(None),
            reverting: Signal::new(None),
        }
    }

    pub fn services(&self) -> Rc<Services> {
        Rc::clone(&self.services.read())
    }

    pub fn screen(&self) -> Screen {
        (self.screen)()
    }

    pub fn module(&self) -> Screen {
        (self.module)()
    }

    pub fn editor(&self) -> Option<Editor> {
        (self.editor)()
    }

    pub fn notice(&self) -> Option<Notice> {
        (self.notice)()
    }

    pub fn blocked(&self) -> Option<(Action, String)> {
        (self.blocked)()
    }

    pub fn quick(&self) -> Option<SpaceId> {
        (self.quick)()
    }

    pub fn text_size(&self) -> u8 {
        (self.text_size)()
    }

    pub fn watch_data(&self) {
        let _ = (self.data)();
    }

    pub fn changed(mut self) {
        *self.data.write() += 1;
    }

    pub fn warn(mut self, message: impl Into<String>) {
        self.notice.set(Some(Notice {
            text: message.into(),
            failure: true,
        }));
    }

    pub fn inform(mut self, message: impl Into<String>) {
        self.notice.set(Some(Notice {
            text: message.into(),
            failure: false,
        }));
    }

    pub fn dismiss(mut self) {
        self.notice.set(None);
    }

    fn close_quick(mut self) {
        self.quick.set(None);
        if self.screen.peek().shows_note() {
            self.send(HostMessage::Focus);
        } else {
            self.focus_new_note();
        }
    }

    fn focus_new_note(&self) {
        let field = self.new_note.peek().clone();
        if let Some(field) = field {
            spawn_forever(async move {
                let _ = field.set_focus(true).await;
            });
        }
    }

    pub fn open_quick(mut self) {
        match self.current_space() {
            Some(space) => {
                self.picking.set(None);
                self.quick.set(Some(space));
            }
            None => self.warn("A localização rápida funciona dentro de um estudo ou projeto."),
        }
    }

    pub fn new_note_field(mut self, element: Rc<MountedData>) {
        self.new_note.set(Some(element));
    }

    fn current_space(&self) -> Option<SpaceId> {
        match *self.screen.peek() {
            Screen::Space(id) => Some(id),
            Screen::Note(_) => self.editor.peek().as_ref().map(|editor| editor.draft.space),
            Screen::Library(id) | Screen::Book(id, _) | Screen::Cards(id) | Screen::Stats(id) => Some(id),
            Screen::Memory(id) | Screen::Beside { space: id, .. } => Some(id),
            Screen::Sync(id) | Screen::Drafts(id) | Screen::Classes(id) => Some(id),
            Screen::Session(Scope::Study(id)) => Some(id),
            _ => None,
        }
    }

    pub fn space_failed<T>(
        self,
        operation: &'static str,
        subject: Subject,
        outcome: Result<T, SpaceError>,
    ) -> Option<T> {
        match outcome {
            Ok(value) => {
                self.changed();
                Some(value)
            }
            Err(error) => {
                self.services().journal.record(operation, subject, space_code(&error));
                self.warn(space_message(&error));
                None
            }
        }
    }

    pub fn note_failed<T>(self, operation: &'static str, subject: Subject, outcome: Result<T, NoteError>) -> Option<T> {
        match outcome {
            Ok(value) => {
                self.changed();
                Some(value)
            }
            Err(error) => {
                self.services().journal.record(operation, subject, note_code(&error));
                self.warn(note_message(&error));
                None
            }
        }
    }

    pub fn connect(mut self) {
        let mut bridge = document::eval(BRIDGE);
        self.bridge.set(Some(bridge));
        spawn_forever(async move {
            while let Ok(value) = bridge.recv::<serde_json::Value>().await {
                match messages::parse(value) {
                    Ok(message) => self.receive(message),
                    Err(_) => self
                        .services()
                        .journal
                        .record("editor.message", Subject::App, "invalid"),
                }
            }
        });
    }

    pub(super) fn send(&self, message: HostMessage) {
        let bridge = *self.bridge.peek();
        if let Some(bridge) = bridge.filter(|_| *self.ready.peek())
            && bridge.send(message).is_err()
        {
            self.services().journal.record("editor.send", Subject::App, "closed");
        }
    }

    fn send_raw(&self, message: HostMessage) {
        if let Some(bridge) = *self.bridge.peek() {
            let _ = bridge.send(message);
        }
    }

    fn receive(mut self, message: FrameMessage) {
        let open = self.editor.peek().as_ref().map(|editor| editor.draft.id);
        let is_open = |document: &str| open.is_some_and(|id| id.to_string() == document);
        match message {
            FrameMessage::Ready => {
                self.ready.set(true);
                self.send(HostMessage::SetTextSize {
                    pixels: *self.text_size.peek(),
                });
                self.show_document();
                self.show_card();
                self.send_preview();
            }
            FrameMessage::CardKey { key } => self.card_key(&key),
            FrameMessage::Presence { active } => self.presence(active),
            FrameMessage::Change { document_id, text } if is_open(&document_id) => {
                if let Some(editor) = self.editor.write().as_mut() {
                    editor.draft.current.body = text;
                    editor.touch();
                }
                self.save();
            }
            FrameMessage::Flushed { request_id, .. } => self.flushed(&request_id),
            FrameMessage::StoreImage {
                document_id,
                request_id,
                file_name,
                data_base64,
                ..
            } if is_open(&document_id) => {
                let stored = BASE64_STANDARD
                    .decode(data_base64)
                    .ok()
                    .and_then(|bytes| self.attach(&file_name, &bytes));
                self.send(match stored {
                    Some(sha256) => HostMessage::ImageStored {
                        document_id,
                        request_id,
                        sha256,
                    },
                    None => HostMessage::ImageFailed {
                        document_id,
                        request_id,
                    },
                });
            }
            FrameMessage::OpenLink { document_id, title } if is_open(&document_id) => {
                self.request(Action::FollowLink(title));
            }
            FrameMessage::OpenExternal { document_id, url } if is_open(&document_id) => {
                if webbrowser::open(&url).is_err() {
                    self.warn("Não foi possível abrir o endereço no navegador.");
                }
            }
            FrameMessage::Key { key, .. } => self.shortcut(&key),
            _ => {}
        }
    }

    pub(crate) fn shortcut(self, key: &str) {
        let module = |screen| self.request(Action::Go(screen));
        match key {
            "1" => module(Screen::Studies),
            "2" => module(Screen::Projects),
            "3" => module(Screen::Review),
            "4" => module(Screen::Search),
            "5" | "f1" => module(Screen::Settings),
            "p" => self.open_quick(),
            "e" => self.toggle_mode(),
            "s" => self.request(Action::Save),
            "n" => match (self.current_space(), self.screen()) {
                (Some(_), Screen::Space(_)) => self.focus_new_note(),
                (Some(space), _) => self.request(Action::Go(Screen::Space(space))),
                (None, _) => self.warn("Entre em um estudo ou projeto para criar uma nota."),
            },
            "l" => match self.current_space() {
                Some(space) if self.is_study(space) => self.request(Action::Go(Screen::Library(space))),
                _ => self.warn("Os livros ficam dentro de um estudo."),
            },
            "f" => self.open_search(),
            "f11" => self.toggle_focus_mode(),
            "f6" => self.switch_side(),
            "escape" => {
                if self.close_picker()
                    || self.close_menu()
                    || self.leave_focus_mode()
                    || self.close_reader_layer()
                    || self.keep_book()
                {
                } else if self.screen() == Screen::Backup {
                    if !self.close_backup_layer() {
                        self.request(Action::Go(Screen::Settings));
                    }
                } else if let Screen::Book(space, _) = self.screen() {
                    self.request(Action::Go(Screen::Library(space)));
                } else if let Screen::Beside { space, .. } = self.screen() {
                    if self.quick.peek().is_some() {
                        self.close_quick();
                    } else {
                        self.request(Action::Go(Screen::Classes(space)));
                    }
                } else if self.screen() == Screen::Evaluation {
                    self.request(Action::Go(Screen::Search));
                } else if self.screen() == Screen::Relations {
                    self.leave_relations();
                } else if let Screen::Library(space) = self.screen() {
                    self.request(Action::Go(Screen::Space(space)));
                } else if self.quick.peek().is_some() {
                    self.close_quick();
                } else if let Screen::Session(_) = self.screen() {
                    self.leave_session();
                } else if let Screen::Cards(space) = self.screen() {
                    if !self.cancel_card_step() {
                        self.request(Action::Go(Screen::Space(space)));
                    }
                } else if let Screen::Sync(space) = self.screen() {
                    if !self.decline_consent() {
                        self.request(Action::Go(Screen::Space(space)));
                    }
                } else if let Screen::Drafts(space) = self.screen() {
                    if !self.cancel_draft_step() {
                        self.request(Action::Go(Screen::Space(space)));
                    }
                } else if let Screen::Memory(space) = self.screen() {
                    if !self.cancel_retention_choice() {
                        self.request(Action::Go(Screen::Space(space)));
                    }
                } else if let Screen::Stats(space) | Screen::Classes(space) = self.screen() {
                    self.request(Action::Go(Screen::Space(space)));
                } else if self.screen() == Screen::Calendar {
                    self.request(Action::Go(Screen::Settings));
                } else if let (Screen::Note(_), Some(space)) = (self.screen(), self.current_space()) {
                    self.request(Action::Go(Screen::Space(space)));
                } else if let Screen::Space(_) = self.screen() {
                    let back = *self.module.peek();
                    self.request(Action::Go(back));
                }
            }
            _ => {}
        }
    }

    pub fn attach(self, file_name: &str, bytes: &[u8]) -> Option<String> {
        let id = self.editor.peek().as_ref().map(|editor| editor.draft.id)?;
        let outcome = self.services().notes().attach_image(id, file_name, bytes);
        self.note_failed("note.attach", Subject::Note(id), outcome)
            .map(|attachment| attachment.sha256.to_string())
    }

    pub fn attach_file(self, file_name: &str, bytes: &[u8]) {
        let Some(id) = self.editor.peek().as_ref().map(|editor| editor.draft.id) else {
            return;
        };
        if let Some(sha256) = self.attach(file_name, bytes) {
            self.send(HostMessage::InsertText {
                document_id: id.to_string(),
                text: format!("![](attachment:{sha256})"),
            });
        }
    }

    pub fn toggle_mode(mut self) {
        let mode = {
            let mut guard = self.editor.write();
            let Some(editor) = guard.as_mut() else {
                return;
            };
            editor.mode = match editor.mode {
                ViewMode::Edit => ViewMode::Preview,
                ViewMode::Preview => ViewMode::Edit,
            };
            editor.mode
        };
        if self.screen.peek().shows_note() {
            self.send(HostMessage::SetMode { mode });
            self.send(HostMessage::Focus);
        }
    }

    pub fn set_text_size(mut self, pixels: u8) {
        self.text_size.set(pixels);
        if let Err(_error) = self.services().settings.set(super::TEXT_SIZE, &pixels.to_string()) {
            self.services().journal.record("settings.save", Subject::App, "storage");
            self.warn("Não foi possível salvar a configuração.");
        }
        self.send(HostMessage::SetTextSize { pixels });
    }

    pub fn edit_title(mut self, title: String) {
        if let Some(editor) = self.editor.write().as_mut() {
            editor.draft.current.title = title;
            editor.touch();
        }
    }

    pub fn edit_tags(mut self, tags: String) {
        if let Some(editor) = self.editor.write().as_mut() {
            editor.draft.current.tags = tags;
            editor.touch();
        }
    }

    fn is_study(&self, space: SpaceId) -> bool {
        let found = self.services().spaces.find(space).ok().flatten();
        found.is_some_and(|space| space.kind == SpaceKind::Study)
    }

    pub fn tick(self) {
        self.tick_calendar();
        if self.services().model.take_arrival() {
            self.index(false);
        }
        self.release_idle_model();
        self.tick_reader();
        self.tick_session();
        let due = self.editor.peek().as_ref().is_some_and(|editor| {
            editor.draft.is_dirty()
                && !editor.draft.conflict
                && !editor.held
                && editor.edited_at.elapsed() >= TITLE_PAUSE
                && editor.failed_at.is_none_or(|at| at.elapsed() >= RETRY)
        });
        if due {
            self.save();
        }
    }

    pub fn save(self) -> bool {
        self.save_reading() && self.save_note()
    }

    fn save_note(mut self) -> bool {
        let services = self.services();
        let outcome = {
            let mut guard = self.editor.write();
            let Some(editor) = guard.as_mut() else {
                return true;
            };
            if !editor.draft.is_dirty() {
                return true;
            }
            if editor.draft.conflict {
                return false;
            }
            let outcome = editor.draft.save(&services.notes());
            editor.error = outcome.as_ref().err().map(note_message);
            let passing = matches!(
                outcome,
                Err(NoteError::Repository(_) | NoteError::Reach(_) | NoteError::Blob(_))
            );
            editor.failed_at = passing.then(Instant::now);
            editor.held = outcome.is_err() && !passing;
            outcome
                .map(|()| editor.draft.id)
                .map_err(|error| (editor.draft.id, error))
        };
        match outcome {
            Ok(id) => {
                self.changed();
                self.send_missing_links(id);
                true
            }
            Err((id, error)) => {
                services
                    .journal
                    .record("note.save", Subject::Note(id), note_code(&error));
                false
            }
        }
    }

    fn resolve_conflict(mut self, overwrite: bool) {
        let services = self.services();
        let outcome = {
            let mut guard = self.editor.write();
            let Some(editor) = guard.as_mut() else {
                return;
            };
            let outcome = if overwrite {
                editor.draft.overwrite_keeping_stored_copy(&services.notes())
            } else {
                editor.draft.keep_mine_as_copy(&services.notes())
            };
            if outcome.is_ok() {
                editor.error = None;
                editor.failed_at = None;
            }
            (editor.draft.id, outcome)
        };
        let (id, outcome) = outcome;
        if let Some(kept) = self.note_failed("note.conflict", Subject::Note(id), outcome) {
            self.blocked.set(None);
            self.inform(format!(
                "A outra versão foi guardada na nota “{}”.",
                kept.title.as_str()
            ));
            self.show_document();
        }
    }

    pub fn request(mut self, action: Action) {
        self.quick.set(None);
        self.picking.set(None);
        let editing = self.screen.peek().shows_note() && self.editor.peek().is_some();
        if !editing || !*self.ready.peek() {
            if self.save() || matches!(action, Action::Resolve { .. }) {
                self.perform(action);
            } else {
                self.block(action);
            }
            return;
        }
        let number = *self.sequence.peek() + 1;
        self.sequence.set(number);
        self.leaving.set(Some((number, action)));
        self.send(HostMessage::Flush {
            request_id: format!("flush-{number}"),
        });
        spawn_forever(async move {
            tokio::time::sleep(FLUSH_TIMEOUT).await;
            let waiting = self
                .leaving
                .peek()
                .as_ref()
                .is_some_and(|(waiting, _)| *waiting == number);
            if waiting {
                let action = self.leaving.write().take().map(|(_, action)| action);
                if let Some(action) = action {
                    self.services().journal.record("editor.flush", Subject::App, "timeout");
                    self.show_window(&action);
                    self.blocked.set(Some((action, sentence("o editor não respondeu"))));
                }
            }
        });
    }

    fn flushed(mut self, request_id: &str) {
        let waiting = self
            .leaving
            .peek()
            .as_ref()
            .map(|(number, _)| format!("flush-{number}"));
        if waiting.as_deref() != Some(request_id) {
            return;
        }
        let Some((_, action)) = self.leaving.write().take() else {
            return;
        };
        if self.save() || matches!(action, Action::Resolve { .. }) {
            self.perform(action);
        } else {
            self.block(action);
        }
    }

    fn show_window(&self, action: &Action) {
        if *action == Action::Close {
            let window = window();
            window.set_visible(true);
            window.set_focus();
        }
    }

    fn block(mut self, action: Action) {
        self.show_window(&action);
        let reason = self.editor.peek().as_ref().and_then(|editor| editor.error.clone());
        let reason = reason.or_else(|| self.reader.peek().as_ref().and_then(|reader| reader.note_error.clone()));
        let reason = reason.unwrap_or_else(|| "há um conflito a resolver".to_owned());
        self.blocked.set(Some((action, sentence(&reason))));
    }

    pub fn retry_leaving(mut self) {
        let Some((action, _)) = self.blocked.write().take() else {
            return;
        };
        if let Some(editor) = self.editor.write().as_mut() {
            editor.failed_at = None;
        }
        self.request(action);
    }

    pub fn stay(mut self) {
        self.blocked.set(None);
        self.jump.set(None);
        self.send(HostMessage::Focus);
    }

    pub fn leave_without_saving(mut self) {
        let Some((action, _)) = self.blocked.write().take() else {
            return;
        };
        self.unload();
        match action {
            Action::Go(_) | Action::Close => self.perform(action),
            _ => self.perform(Action::Go(self.module())),
        }
    }

    pub(super) fn unload(self) {
        self.unload_note();
        self.unload_reader();
    }

    pub(super) fn unload_note(mut self) {
        self.end_session();
        self.hide_preview();
        self.editor.set(None);
        self.shown.read().set(None);
    }

    fn perform(mut self, action: Action) {
        self.blocked.set(None);
        match action {
            Action::Go(screen) => self.go(screen),
            Action::Close => self.close(),
            Action::Save => {}
            Action::Resolve { overwrite } => self.resolve_conflict(overwrite),
            Action::Trash => self.trash(),
            Action::SaveTemplate => self.save_template(),
            Action::FollowLink(title) => self.follow(&title),
        }
    }

    fn go(mut self, screen: Screen) {
        self.notice.set(None);
        self.removing.set(None);
        self.reverting.set(None);
        self.retention_choice.set(None);
        if let Screen::Note(id) = screen {
            self.load(id);
            return;
        }
        if let Screen::Beside { space, book, class } = screen {
            self.open_beside(space, book, class);
            return;
        }
        let previous = *self.screen.peek();
        let kept = screen.book().is_some() && screen.book() == self.open_book();
        self.unload_note();
        if !kept {
            self.unload_reader();
        }
        self.grant(screen);
        match screen {
            Screen::Book(space, book) => {
                if !kept && !self.load_book(space, book) {
                    self.grant(Screen::Library(space));
                    self.screen.set(Screen::Library(space));
                    return;
                }
                if kept {
                    self.focus_book();
                    self.follow_jump();
                }
                self.module.set(Screen::Studies);
            }
            Screen::Library(_) => self.module.set(Screen::Studies),
            Screen::Space(id) => {
                let space = self.services().spaces.find(id).ok().flatten();
                if let Some(space) = space {
                    self.module.set(match space.kind {
                        SpaceKind::Study => Screen::Studies,
                        SpaceKind::Project => Screen::Projects,
                    });
                }
            }
            Screen::Cards(_)
            | Screen::Stats(_)
            | Screen::Memory(_)
            | Screen::Sync(_)
            | Screen::Drafts(_)
            | Screen::Classes(_) => self.module.set(Screen::Studies),
            Screen::Session(scope) => {
                let back = match previous {
                    Screen::Space(_) | Screen::Cards(_) => previous,
                    _ => Screen::Review,
                };
                if back == Screen::Review {
                    self.module.set(Screen::Review);
                }
                self.screen.set(screen);
                self.start_session(scope, back);
                return;
            }
            Screen::Backup | Screen::Calendar => self.module.set(Screen::Settings),
            Screen::Relations => {}
            Screen::Evaluation => self.module.set(Screen::Search),
            module => self.module.set(module),
        }
        if let Screen::Cards(space) = screen {
            self.open_cards(space);
        }
        if let Screen::Drafts(space) = screen {
            self.open_drafts(space);
        }
        if matches!(screen, Screen::Sync(_)) {
            self.open_sync();
        }
        self.new_note.set(None);
        self.screen.set(screen);
    }

    fn load(mut self, id: NoteId) {
        let Some(note) = self.fetch(id) else {
            return;
        };
        self.unload_reader();
        self.end_session();
        self.hide_preview();
        self.grant(Screen::Note(id));
        self.screen.set(Screen::Note(id));
        self.edit(&note);
    }

    pub(super) fn fetch(self, id: NoteId) -> Option<Note> {
        let outcome = self.services().notes().open(id);
        self.note_failed("note.open", Subject::Note(id), outcome)
    }

    pub(super) fn edit(mut self, note: &Note) {
        self.shown.read().set(Some(Shown::Note(note.id)));
        self.editor.set(Some(Editor {
            draft: Draft::open(note),
            mode: ViewMode::Edit,
            error: None,
            edited_at: Instant::now(),
            failed_at: None,
            held: false,
        }));
        self.show_document();
    }

    fn missing_links(&self, id: NoteId) -> Vec<String> {
        let links = self.services().notes().links(id).unwrap_or_default();
        let missing = links.into_iter().filter(|link| link.target.is_none());
        missing.map(|link| link.title.as_str().to_owned()).collect()
    }

    fn send_missing_links(&self, id: NoteId) {
        self.send(HostMessage::SetMissingLinks {
            document_id: id.to_string(),
            titles: self.missing_links(id),
        });
    }

    fn show_document(&self) {
        let Some(editor) = self.editor.peek().clone() else {
            return;
        };
        self.send(HostMessage::SetDocument {
            document_id: editor.draft.id.to_string(),
            text: editor.draft.current.body,
            missing_links: self.missing_links(editor.draft.id),
        });
        self.send(HostMessage::SetMode { mode: editor.mode });
        self.send_raw(HostMessage::Focus);
    }

    fn follow(self, title: &str) {
        let Some(id) = self.editor.peek().as_ref().map(|editor| editor.draft.id) else {
            return;
        };
        let outcome = self.services().notes().links(id);
        let Some(links) = self.note_failed("note.links", Subject::Note(id), outcome) else {
            return;
        };
        let key = Title::new(title).ok();
        let target = links
            .into_iter()
            .find(|link| key.as_ref().is_some_and(|key| key.key() == link.title.key()))
            .and_then(|link| link.target);
        match target {
            Some(found) => self.go(Screen::Note(found.note.id)),
            None => {
                self.inform(format!("Nota não encontrada: “{title}”."));
                self.send(HostMessage::Focus);
            }
        }
    }

    fn trash(self) {
        let Some((id, space)) = self.editor.peek().as_ref().map(|e| (e.draft.id, e.draft.space)) else {
            return;
        };
        let outcome = self.services().notes().trash(id);
        if self.note_failed("note.trash", Subject::Note(id), outcome).is_some() {
            let screen = *self.screen.peek();
            let beside = matches!(screen, Screen::Beside { .. });
            self.go(if beside { screen } else { Screen::Space(space) });
        }
    }

    fn save_template(self) {
        let Some(editor) = self.editor.peek().clone() else {
            return;
        };
        let draft = editor.draft;
        let outcome = self
            .services()
            .notes()
            .create_template(draft.space, &draft.current.title, &draft.current.body);
        if self
            .note_failed("template.create", Subject::Note(draft.id), outcome)
            .is_some()
        {
            self.inform(format!("Modelo “{}” salvo neste espaço.", draft.current.title.trim()));
        }
    }

    fn close(self) {
        let window = window();
        if !window.is_maximized() && !window.is_minimized() {
            let size = window.inner_size().to_logical::<f64>(window.scale_factor());
            let text = format!("{:.0}x{:.0}", size.width, size.height);
            if self.services().settings.set(super::WINDOW_SIZE, &text).is_err() {
                self.services().journal.record("settings.save", Subject::App, "storage");
            }
        }
        if self.stop_work() {
            self.inform("Encerrando as tarefas em andamento…");
            spawn_forever(async move {
                self.work_stopped().await;
                self.quit();
            });
        } else {
            self.quit();
        }
    }

    fn quit(self) {
        let window = window();
        // The window leaves first: closing may wait for a backup to let go of the Drive.
        window.set_visible(false);
        self.calendar_host().shutdown();
        self.backup_host().shutdown();
        self.services().journal.record("app.close", Subject::App, "ok");
        window.set_close_behavior(WindowCloseBehaviour::WindowCloses);
        window.close();
    }
}
