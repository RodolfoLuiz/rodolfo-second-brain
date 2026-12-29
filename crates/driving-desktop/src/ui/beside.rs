use std::collections::BTreeMap;

use classes::{Assignment, ClassError, ClassEvent};
use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use dioxus_desktop::window;
use kernel::{AnnotationId, ClassId, NoteId, Sha256, SpaceId};
use reading::{Annotation, ClassMark};
use time::{Duration, OffsetDateTime};

use super::book::{clipped, kind_code};
use super::controller::focus;
use super::shelf::focus_by_id;
use super::{Action, Ctl, Screen};
use crate::journal::{Subject, class_code, reading_code};
use crate::messages::HostMessage;
use crate::wording::{class_message, class_time, kind_name};

const SPLIT: &str = "reader.split";
const SMALLEST_SIDE: f64 = 320.0;
const SPLIT_STEP: f64 = 5.0;
const MOST_CHOICES: usize = 50;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Note,
    Marks,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Side {
    pub tab: Tab,
    // Why the class has no note to show.
    pub missing: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Book(ClassId),
    Class,
    ClassOf(AnnotationId),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Picking {
    space: SpaceId,
    pick: Pick,
    // The control that asked, which takes the focus back.
    from: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Chosen {
    Go(Screen),
    Assign(AnnotationId, Option<ClassId>),
}

#[derive(Clone, PartialEq, Eq)]
struct Choice {
    label: String,
    detail: String,
    chosen: Chosen,
}

fn away(event: &ClassEvent, now: OffsetDateTime) -> Duration {
    if event.start > now {
        event.start - now
    } else if event.end < now {
        now - event.end
    } else {
        Duration::ZERO
    }
}

fn stored_split(ctl: Ctl) -> f64 {
    let stored = ctl.services().settings.get(SPLIT).ok().flatten();
    let split = stored.and_then(|text| text.parse::<f64>().ok());
    split.filter(|split| (1.0..=99.0).contains(split)).unwrap_or(50.0)
}

fn window_width() -> f64 {
    let window = window();
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    size.width.max(1.0)
}

fn split_bounds() -> (f64, f64) {
    let low = (SMALLEST_SIDE / window_width() * 100.0).min(50.0);
    (low, 100.0 - low)
}

impl Ctl {
    pub fn side(self) -> Side {
        (self.side)()
    }

    pub fn note_beside(self) -> bool {
        let side = self.side.read();
        side.tab == Tab::Note && side.missing.is_none()
    }

    pub fn menu_open(self) -> bool {
        (self.menu)()
    }

    pub fn toggle_menu(mut self) {
        let open = *self.menu.peek();
        self.menu.set(!open);
    }

    pub(super) fn close_menu(mut self) -> bool {
        let open = *self.menu.peek();
        if open {
            self.menu.set(false);
            focus_by_id("show-menu");
        }
        open
    }

    pub(super) fn open_class(self) -> Option<ClassId> {
        match *self.screen.peek() {
            Screen::Beside { class, .. } => Some(class),
            _ => None,
        }
    }

    // Classes still disputed between studies are left out.
    fn study_classes(self, space: SpaceId) -> Vec<ClassEvent> {
        let services = self.services();
        let views = services.classes().list(space).unwrap_or_else(|error| {
            let subject = Subject::Space(space);
            services.journal.record("class.list", subject, class_code(&error));
            Vec::new()
        });
        let settled = views
            .into_iter()
            .filter(|view| matches!(view.assignment, Assignment::Study(_)));
        settled.map(|view| view.event).collect()
    }

    pub(super) fn class_names(self) -> BTreeMap<ClassId, String> {
        let space = self.reader.peek().as_ref().map(|reader| reader.space);
        let classes = space.map(|space| self.study_classes(space)).unwrap_or_default();
        classes.into_iter().map(|event| (event.id, event.title)).collect()
    }

    fn class_marks(self, space: SpaceId, class: ClassId) -> Vec<ClassMark> {
        let services = self.services();
        let marks = services.library.reading().class_marks(space, class);
        marks.unwrap_or_else(|error| {
            let subject = Subject::Space(space);
            services.journal.record("class.marks", subject, reading_code(&error));
            Vec::new()
        })
    }

    pub(super) fn open_beside(mut self, space: SpaceId, book: Sha256, class: ClassId) {
        let services = self.services();
        let (note, missing) = match services.classes().open_note(class) {
            Ok(note) => (Some(note), None),
            Err(error @ ClassError::NoteTrashed) => (None, Some(class_message(&error))),
            Err(ClassError::Archived) => (None, Some("Esta aula não tem nota.".to_owned())),
            Err(error) => {
                let subject = Subject::Space(space);
                services.journal.record("class.open_note", subject, class_code(&error));
                self.warn(class_message(&error));
                return;
            }
        };
        let same_class = self.open_class() == Some(class);
        self.end_session();
        self.hide_preview();
        let kept = self.open_book() == Some((space, book));
        let screen = Screen::Beside { space, book, class };
        if !kept {
            self.unload_reader();
            self.grant(screen);
            if !self.load_book(space, book) {
                self.unload();
                self.grant(Screen::Library(space));
                self.screen.set(Screen::Library(space));
                return;
            }
        }
        let tab = match (&missing, same_class) {
            (Some(_), _) => Tab::Marks,
            (None, true) => self.side.peek().tab,
            (None, false) => Tab::Note,
        };
        self.side.set(Side { tab, missing });
        self.menu.set(false);
        self.module.set(Screen::Studies);
        self.screen.set(screen);
        self.show_class_note(note);
        self.remember_book(space, class, book);
        self.changed();
        if kept {
            self.follow_jump();
        }
    }

    fn show_class_note(self, note: Option<NoteId>) {
        let open = self.editor.peek().as_ref().map(|editor| editor.draft.id);
        match note {
            None => self.unload_note(),
            Some(note) if open == Some(note) => {
                if self.note_beside() && self.jump.peek().is_none() {
                    self.send(HostMessage::Focus);
                }
            }
            Some(note) => {
                self.unload_note();
                if let Some(note) = self.fetch(note) {
                    self.edit(&note);
                }
            }
        }
    }

    fn remember_book(self, space: SpaceId, class: ClassId, book: Sha256) {
        if self.reader.peek().as_ref().is_none_or(|reader| reader.read_only) {
            return;
        }
        let services = self.services();
        if let Err(error) = services.library.reading().set_last_book(space, class, book) {
            let subject = Subject::Space(space);
            services
                .journal
                .record("class.last_book", subject, reading_code(&error));
        }
    }

    pub fn show_tab(mut self, tab: Tab) {
        self.side.write().tab = tab;
        if tab == Tab::Note {
            self.send(HostMessage::Focus);
        }
    }

    pub fn close_book_beside(self, space: SpaceId) {
        let note = self.editor.peek().as_ref().map(|editor| editor.draft.id);
        let screen = note.map_or(Screen::Classes(space), Screen::Note);
        self.request(Action::Go(screen));
    }

    pub(super) fn switch_side(self) {
        if self.open_class().is_none() {
            return;
        }
        spawn_forever(async move {
            let asked = document::eval("return !!document.activeElement?.closest('.reader')").await;
            if asked.is_ok_and(|inside| inside == true) {
                if self.note_beside() {
                    self.send(HostMessage::Focus);
                } else {
                    focus_by_id("class-marks");
                }
            } else {
                self.focus_book();
            }
        });
    }

    pub fn split(self) -> f64 {
        let chosen = *self.split.read();
        chosen.unwrap_or_else(|| stored_split(self))
    }

    fn set_split(mut self, percent: f64) {
        let (low, high) = split_bounds();
        self.split.set(Some(percent.clamp(low, high)));
    }

    fn drag_to(self, x: f64) {
        self.set_split(x / window_width() * 100.0);
    }

    fn save_split(self) {
        let split = format!("{:.1}", self.split());
        if self.services().settings.set(SPLIT, &split).is_err() {
            self.services().journal.record("settings.save", Subject::App, "storage");
            self.warn("Não foi possível salvar a configuração.");
        }
    }

    fn stop_dragging(mut self) {
        if *self.dragging.peek() {
            self.dragging.set(false);
            self.save_split();
        }
    }

    pub fn pick(mut self, space: SpaceId, pick: Pick, from: impl Into<String>) {
        self.quick.set(None);
        self.picking.set(Some(Picking {
            space,
            pick,
            from: from.into(),
        }));
    }

    pub(super) fn close_picker(mut self) -> bool {
        let closed = self.picking.take();
        if let Some(picking) = &closed {
            focus_by_id(&picking.from);
        }
        closed.is_some()
    }

    fn choices(self, picking: &Picking) -> Vec<Choice> {
        let space = picking.space;
        let services = self.services();
        let open = *self.screen.peek();
        if let Pick::Book(class) = picking.pick {
            let reading = services.library.reading();
            let last = reading.last_book(space, class).unwrap_or_default();
            let mut shelf = reading.shelf(space).unwrap_or_default();
            shelf.retain(|held| self.open_class() != Some(class) || open.book() != Some((space, held.book.sha256)));
            shelf.sort_by_key(|held| Some(held.book.sha256) != last);
            let choice = |held: reading::ShelfBook| {
                let book = held.book.sha256;
                Choice {
                    label: held.title().as_str().to_owned(),
                    detail: if Some(book) == last {
                        "último usado nesta aula"
                    } else {
                        ""
                    }
                    .to_owned(),
                    chosen: Chosen::Go(Screen::Beside { space, book, class }),
                }
            };
            return shelf.into_iter().map(choice).collect();
        }
        let now = services.clock.now_utc();
        let mut classes = self.study_classes(space);
        classes.sort_by_key(|event| away(event, now));
        let current = match picking.pick {
            Pick::ClassOf(id) => self.class_of(space, id),
            _ => self.open_class(),
        };
        let mut choices = Vec::new();
        if let (Pick::ClassOf(id), Some(_)) = (picking.pick, current) {
            choices.push(Choice {
                label: "Sem aula".to_owned(),
                detail: "a marcação continua no livro".to_owned(),
                chosen: Chosen::Assign(id, None),
            });
        }
        for event in classes.into_iter().filter(|event| Some(event.id) != current) {
            let chosen = match (picking.pick, open.book()) {
                (Pick::ClassOf(id), _) => Chosen::Assign(id, Some(event.id)),
                (_, Some((space, book))) => Chosen::Go(Screen::Beside {
                    space,
                    book,
                    class: event.id,
                }),
                _ => continue,
            };
            let mut detail = class_time(services.clock.as_ref(), &event);
            if event.removed {
                detail.push_str(" · removida da agenda");
            }
            choices.push(Choice {
                label: event.title,
                detail,
                chosen,
            });
        }
        choices
    }

    fn class_of(self, space: SpaceId, id: AnnotationId) -> Option<ClassId> {
        self.services().library.reading().annotation(space, id).ok()?.class
    }

    fn choose(self, chosen: Chosen) {
        match chosen {
            Chosen::Go(screen) => self.request(Action::Go(screen)),
            Chosen::Assign(id, class) => {
                let space = self.picking.peek().as_ref().map(|picking| picking.space);
                self.close_picker();
                if let Some(space) = space {
                    self.assign(space, id, class);
                }
            }
        }
    }

    pub(super) fn open_jump(mut self, space: SpaceId, class: ClassId, mark: &Annotation) {
        if self.open_book() == Some((space, mark.book)) {
            self.go_to_mark(mark.id);
        } else {
            self.jump.set(Some(mark.anchor.cfi().as_str().to_owned()));
            self.request(Action::Go(Screen::Beside {
                space,
                book: mark.book,
                class,
            }));
        }
    }
}

#[component]
pub fn Divider() -> Element {
    let ctl = use_context::<Ctl>();
    let split = ctl.split();
    let (low, high) = split_bounds();
    let mut dragging = ctl.dragging;
    rsx! {
        div {
            class: "divider",
            id: "divider",
            role: "separator",
            tabindex: "0",
            title: "Arraste ou use as setas",
            aria_label: "Divisão entre o livro e a aula",
            aria_orientation: "vertical",
            aria_valuemin: "{low:.0}",
            aria_valuemax: "{high:.0}",
            aria_valuenow: "{split:.0}",
            onmousedown: move |event| {
                event.prevent_default();
                dragging.set(true);
            },
            onmouseup: move |_| ctl.stop_dragging(),
            onkeydown: move |event| {
                let step = match event.key() {
                    Key::ArrowLeft => -SPLIT_STEP,
                    Key::ArrowRight => SPLIT_STEP,
                    _ => return,
                };
                event.prevent_default();
                ctl.set_split(split.clamp(low, high) + step);
                ctl.save_split();
            },
        }
        if dragging() {
            div {
                class: "drag-layer",
                onmousemove: move |event| {
                    if event.held_buttons().is_empty() {
                        ctl.stop_dragging();
                    } else {
                        ctl.drag_to(event.client_coordinates().x);
                    }
                },
                onmouseup: move |event| {
                    ctl.drag_to(event.client_coordinates().x);
                    ctl.stop_dragging();
                },
            }
        }
    }
}

#[component]
pub fn ClassHead(space: SpaceId, book: Sha256, class: ClassId) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let side = ctl.side();
    let event = ctl.study_classes(space).into_iter().find(|event| event.id == class);
    let title = event.as_ref().map(|event| event.title.clone()).unwrap_or_default();
    let when = event
        .as_ref()
        .map(|event| class_time(ctl.services().clock.as_ref(), event));
    let removed = event.is_some_and(|event| event.removed);
    let count = ctl.class_marks(space, class).len();
    let pressed = |tab: Tab| if side.tab == tab { "true" } else { "false" };
    rsx! {
        section { class: "class-head", aria_label: "Aula em uso",
            div { class: "row",
                h2 { id: "class-title", "{title}" }
                span { class: "muted", {when.unwrap_or_default()} }
                if removed {
                    span { class: "badge broken", "removida da agenda" }
                }
            }
            div { class: "row",
                if side.missing.is_none() {
                    button { id: "tab-note", aria_pressed: pressed(Tab::Note), onclick: move |_| ctl.show_tab(Tab::Note), "Nota" }
                }
                button { id: "tab-marks", aria_pressed: pressed(Tab::Marks), onclick: move |_| ctl.show_tab(Tab::Marks),
                    "Marcações ({count})"
                }
                button { id: "change-book", onclick: move |_| ctl.pick(space, Pick::Book(class), "change-book"), "Trocar livro" }
                button { id: "change-class", onclick: move |_| ctl.pick(space, Pick::Class, "change-class"), "Trocar aula" }
                button { onclick: move |_| ctl.close_book_beside(space), "Fechar livro" }
                button { onclick: move |_| ctl.request(Action::Go(Screen::Book(space, book))), "Fechar aula" }
            }
            if let Some(missing) = side.missing {
                p { class: "muted", id: "class-note-missing", "{missing}" }
            }
        }
    }
}

pub fn class_button(
    ctl: Ctl,
    space: SpaceId,
    mark: AnnotationId,
    list: &str,
    name: Option<&str>,
    locked: bool,
) -> Element {
    let id = format!("{list}-class-{mark}");
    let label = name.map_or_else(|| "Vincular a uma aula".to_owned(), |name| format!("Aula: {name}"));
    rsx! {
        button {
            id: "{id}",
            disabled: locked,
            onclick: move |_| ctl.pick(space, Pick::ClassOf(mark), id.clone()),
            "{label}"
        }
    }
}

#[component]
pub fn ClassMarks(space: ReadSignal<SpaceId>, class: ReadSignal<ClassId>) -> Element {
    let ctl = use_context::<Ctl>();
    let marks = use_memo(move || {
        ctl.watch_data();
        ctl.class_marks(space(), class())
    });
    let name = use_memo(move || {
        ctl.watch_data();
        let classes = ctl.study_classes(space());
        classes
            .into_iter()
            .find(|event| event.id == class())
            .map(|event| event.title)
    });
    let (space, class) = (space(), class());
    let Some(reader) = ctl.reader() else {
        return rsx! {};
    };
    let listed = marks();
    let name = name();
    rsx! {
        section { class: "class-marks", id: "class-marks", tabindex: "-1", aria_label: "Marcações da aula",
            if listed.is_empty() {
                p { class: "muted", "Nenhuma marcação nesta aula. O que você marcar no livro com ela aberta aparece aqui." }
            }
            ul { class: "marks",
                for ClassMark { book, mark } in listed {
                    li { key: "{mark.id}", class: "mark-item",
                        p { class: "mark-kind",
                            span { class: "chip {kind_code(mark.mark)}", aria_hidden: "true" }
                            "{kind_name(mark.mark)}"
                            span { class: "muted", " · {book.title().as_str()}" }
                            if !mark.anchor.chapter().is_empty() {
                                span { class: "muted", " · {mark.anchor.chapter()}" }
                            }
                        }
                        if !mark.anchor.quote().is_empty() {
                            blockquote { {clipped(mark.anchor.quote())} }
                        }
                        if reader.lost.contains_key(&mark.id) {
                            p { class: "lost", "Sem posição no livro: o trecho não foi encontrado." }
                        }
                        if let Some(note) = &mark.note {
                            p { class: "mark-note", "{note.as_str()}" }
                        }
                        div { class: "row",
                            if !reader.lost.contains_key(&mark.id) {
                                button {
                                    onclick: {
                                        let mark = mark.clone();
                                        move |_| ctl.open_jump(space, class, &mark)
                                    },
                                    "Ir ao trecho"
                                }
                            }
                            {class_button(ctl, space, mark.id, "aside", name.as_deref(), reader.read_only)}
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn Picker() -> Element {
    let ctl = use_context::<Ctl>();
    match (ctl.picking)() {
        Some(picking) => rsx! { Choices { picking } },
        None => rsx! {},
    }
}

#[component]
fn Choices(picking: Picking) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let mut query = use_signal(String::new);
    let space = picking.space;
    let all = ctl.choices(&picking);
    let books = matches!(picking.pick, Pick::Book(_));
    let title = match picking.pick {
        Pick::Book(_) => "Escolher o livro",
        Pick::Class => "Escolher a aula",
        Pick::ClassOf(_) => "Escolher a aula da marcação",
    };
    let (empty, way_out, place) = if !books {
        (
            "Nenhuma outra aula neste estudo.",
            "Ir para as aulas",
            Screen::Classes(space),
        )
    } else if ctl.open_class().is_some() {
        (
            "Nenhum outro livro neste estudo.",
            "Ir para os livros",
            Screen::Library(space),
        )
    } else {
        (
            "Este estudo ainda não tem livros.",
            "Adicionar livros",
            Screen::Library(space),
        )
    };
    let none = all.is_empty();
    let wanted = query().trim().to_lowercase();
    let mut found: Vec<Choice> = all
        .into_iter()
        .filter(|one| format!("{} {}", one.label, one.detail).to_lowercase().contains(&wanted))
        .collect();
    let hidden = found.len().saturating_sub(MOST_CHOICES);
    found.truncate(MOST_CHOICES);
    let first = found.first().map(|one| one.chosen);
    rsx! {
        div { class: "overlay", role: "dialog", aria_label: title, id: "picker",
            div { class: "row",
                strong { class: "grow", "{title}" }
                button { onclick: move |_| { ctl.close_picker(); }, "Cancelar" }
            }
            form {
                onsubmit: move |event| {
                    event.prevent_default();
                    if let Some(first) = first {
                        ctl.choose(first);
                    }
                },
                input {
                    id: "pick-filter",
                    aria_label: "Parte do título",
                    placeholder: "Filtrar",
                    value: "{query}",
                    onmounted: focus,
                    oninput: move |event| query.set(event.value()),
                }
                button { r#type: "submit", hidden: true, "Escolher" }
            }
            if none {
                p { class: "muted", "{empty}" }
                button { onclick: move |_| ctl.request(Action::Go(place)), "{way_out}" }
            } else if found.is_empty() {
                p { class: "muted", "Nada encontrado com esse texto." }
            }
            ul { class: "list", id: "choices",
                for (index, one) in found.into_iter().enumerate() {
                    li { key: "{index}",
                        button { class: "title", onclick: move |_| ctl.choose(one.chosen), "{one.label}" }
                        span { class: "muted", "{one.detail}" }
                    }
                }
            }
            if hidden > 0 {
                p { class: "muted", "Mais {hidden}: filtre pelo título ou pela data." }
            }
        }
    }
}
