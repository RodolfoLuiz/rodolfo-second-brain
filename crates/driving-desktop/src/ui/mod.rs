mod background;
mod backup;
mod beside;
mod book;
mod calendar;
mod cards;
mod classes;
mod controller;
mod drafts;
mod evaluation;
mod lists;
mod llm;
mod memory;
mod model;
mod note;
mod origin;
mod projects;
mod reading;
mod relations;
mod review;
mod search;
mod settings;
mod shelf;
mod space;
mod sync;

use dioxus_desktop::tao::window::UserAttentionType;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;
use dioxus_desktop::{WindowCloseBehaviour, WindowEvent, tao::event::Event as TaoEvent, use_wry_event_handler, window};
use spaces::SpaceKind;

use crate::frame::Shown;
use crate::model_host::ModelState;
use crate::services::Services;
use crate::theme;
use crate::window::About;

pub use controller::{Action, Ctl, Screen};
pub use reading::{BOOK_TEXT_SIZE, SharedAccess};

pub const WINDOW_SIZE: &str = "window.size";
pub const TEXT_SIZE: &str = "editor.text_size";

pub fn parse_size(text: &str) -> Option<(f64, f64)> {
    let (width, height) = text.split_once('x')?;
    let size = (width.parse::<f64>().ok()?, height.parse::<f64>().ok()?);
    let sane = |value: f64| (400.0..=10_000.0).contains(&value);
    (sane(size.0) && sane(size.1)).then_some(size)
}

#[derive(Clone)]
pub(crate) struct Boot {
    pub services: Result<Rc<Services>, String>,
    pub shown: Rc<Cell<Option<Shown>>>,
    pub about: About,
    pub focus_requested: Rc<dyn Fn() -> bool>,
    pub access: SharedAccess,
    pub picked: Option<PathBuf>,
}

#[component]
pub(crate) fn App() -> Element {
    let boot = use_context::<Boot>();
    let requested = boot.focus_requested;
    use_future(move || {
        let requested = Rc::clone(&requested);
        async move {
            loop {
                tokio::time::sleep(Duration::from_millis(200)).await;
                if requested() {
                    let window = window();
                    window.set_visible(true);
                    window.set_minimized(false);
                    window.set_focus();
                    window.request_user_attention(Some(UserAttentionType::Informational));
                }
            }
        }
    });
    let style = format!("{}\n{}", theme::root_variables(), theme::STYLESHEET);
    rsx! {
        style { dangerous_inner_html: style }
        match boot.services {
            Ok(services) => rsx! { Shell { services: controller::Handle(services) } },
            Err(message) => rsx! { Failure { message } },
        }
    }
}

#[component]
fn Failure(message: String) -> Element {
    let about = use_context::<Boot>().about;
    rsx! {
        main { div { class: "page", role: "alert",
            h1 { "Não foi possível abrir os dados" }
            p { "{message}" }
            p { class: "muted", "Pasta dos dados: {about.data_folder.display()}" }
            p { class: "muted", "Nada foi apagado. Feche o app e resolva o problema antes de abrir de novo." }
            button { onmounted: controller::focus, onclick: move |_| window().close(), "Fechar" }
        } }
    }
}

#[component]
fn Shell(services: controller::Handle) -> Element {
    let boot = use_context::<Boot>();
    let ctl = use_context_provider(|| Ctl::new(services.0, boot.shown.clone(), boot.access.clone()));
    use_hook(|| window().set_close_behavior(WindowCloseBehaviour::WindowHides));
    use_hook(move || {
        let host = ctl.backup_host();
        let model_installed = ctl.services().model.state() == ModelState::Installed;
        if let Some(notice) = host.take_notice(model_installed) {
            ctl.inform(notice);
        }
        host.start_daily();
        ctl.services().tuning.start();
        ctl.index(true);
    });
    use_wry_event_handler(move |event, _| {
        let TaoEvent::WindowEvent { event, window_id, .. } = event else {
            return;
        };
        if matches!(event, WindowEvent::CloseRequested) && *window_id == window().id() {
            ctl.request(Action::Close);
        }
    });
    use_future(move || async move {
        loop {
            tokio::time::sleep(Duration::from_millis(250)).await;
            ctl.tick();
        }
    });
    let screen = ctl.screen();
    let beside = matches!(screen, Screen::Beside { .. });
    let editing = matches!(screen, Screen::Note(_)) || (beside && ctl.note_beside());
    let split = ctl.split();
    let opened = *ctl.opened.read();
    rsx! {
        div { class: "app",
            if !ctl.focus_mode() && (!beside || ctl.menu_open()) {
                Nav { over: beside }
            }
            main { class: if beside { "beside" }, style: if beside { "grid-template-columns: minmax(320px, {split}fr) 9px minmax(320px, {100.0 - split}fr)" },
                div { class: "alerts", Alerts {} }
                match screen {
                    Screen::Studies => rsx! { lists::SpaceList { key: "{SpaceKind::Study:?}", kind: SpaceKind::Study } },
                    Screen::Projects => rsx! { lists::SpaceList { key: "{SpaceKind::Project:?}", kind: SpaceKind::Project } },
                    Screen::Review => rsx! { review::ReviewHome {} },
                    Screen::Search => rsx! { search::SearchView {} },
                    Screen::Relations => rsx! { relations::RelationsView {} },
                    Screen::Evaluation => rsx! { evaluation::EvaluationView {} },
                    Screen::Settings => rsx! { settings::Settings {} },
                    Screen::Backup => rsx! { backup::Backup {} },
                    Screen::Calendar => rsx! { calendar::Calendar {} },
                    Screen::Classes(id) => rsx! { classes::Classes { key: "{id}", id } },
                    Screen::Space(id) => rsx! { space::SpaceView { key: "{id}", id } },
                    Screen::Note(_) => rsx! { note::NoteHead {} },
                    Screen::Library(space) => rsx! { shelf::Shelf { key: "{space}", space } },
                    Screen::Book(..) | Screen::Beside { .. } => rsx! {
                        for one in [opened] {
                            book::BookView { key: "{one}" }
                        }
                    },
                    Screen::Cards(id) => rsx! { cards::CardList { key: "{id}", id } },
                    Screen::Stats(id) => rsx! { cards::Statistics { key: "{id}", id } },
                    Screen::Memory(id) => rsx! { memory::MemoryModel { key: "{id}", id } },
                    Screen::Session(_) => rsx! { review::SessionHead {} },
                    Screen::Sync(id) => rsx! { sync::SyncView { key: "{id}", id } },
                    Screen::Drafts(id) => rsx! { drafts::DraftList { key: "{id}", id } },
                }
                if let Screen::Beside { space, book, class } = screen {
                    beside::Divider {}
                    beside::ClassHead { space, book, class }
                    if editing {
                        note::NoteHead {}
                    } else {
                        beside::ClassMarks { space, class }
                    }
                }
                iframe {
                    id: "editor-frame",
                    title: "Editor da nota",
                    "sandbox": "allow-scripts allow-same-origin",
                    hidden: !editing
                        && !(matches!(screen, Screen::Session(_)) && ctl.card_is_shown())
                        && !(matches!(screen, Screen::Drafts(_)) && ctl.has_preview()),
                    onmounted: move |_| ctl.connect(),
                }
                if editing {
                    note::NoteFoot {}
                }
                if matches!(screen, Screen::Session(_)) {
                    review::SessionFoot {}
                }
            }
            space::QuickOpen {}
            beside::Picker {}
        }
    }
}

#[component]
fn Nav(over: bool) -> Element {
    let ctl = use_context::<Ctl>();
    let current = ctl.module();
    let items = [
        ("Estudos", Screen::Studies),
        ("Projetos", Screen::Projects),
        ("Revisão", Screen::Review),
        ("Busca", Screen::Search),
        ("Configurações", Screen::Settings),
    ];
    rsx! {
        nav { aria_label: "Módulos", class: if over { "over" },
            for (index, (label, screen)) in items.into_iter().enumerate() {
                button {
                    key: "{label}",
                    aria_current: if current == screen { "page" } else { "false" },
                    title: "Ctrl+{index + 1}",
                    onclick: move |_| ctl.request(Action::Go(screen)),
                    "{label}"
                }
            }
            div { class: "spacer" }
            p { class: "muted",
                kbd { "Ctrl+1…5" }
                " módulos"
                br {}
                kbd { "F1" }
                " atalhos"
            }
        }
    }
}

#[component]
fn Alerts() -> Element {
    let ctl = use_context::<Ctl>();
    let notice = ctl.notice();
    let blocked = ctl.blocked();
    rsx! {
        if let Some((action, reason)) = blocked {
            div { class: "alert", role: "alert",
                p { "Não foi possível salvar. {reason} O texto continua na tela." }
                div { class: "row",
                    button { class: "primary", onmounted: controller::focus, onclick: move |_| ctl.retry_leaving(),
                        "Tentar de novo" }
                    button { onclick: move |_| ctl.stay(), "Continuar editando" }
                    button { class: "danger", onclick: move |_| ctl.leave_without_saving(),
                        if action == Action::Close { "Fechar sem salvar" } else { "Sair sem salvar" }
                    }
                }
            }
        }
        if let Some(notice) = notice {
            div {
                class: if notice.failure { "alert" } else { "alert info" },
                role: if notice.failure { "alert" } else { "status" },
                p { "{notice.text}" }
                div { class: "row",
                    button { onclick: move |_| ctl.dismiss(), "Fechar aviso" }
                }
            }
        }
    }
}
