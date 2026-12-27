use dioxus::prelude::*;
use spaces::{Space, SpaceKind};

use super::controller::focus;
use super::{Action, Ctl, Screen};
use crate::journal::Subject;
use crate::wording::space_message;

fn sorted(ctl: Ctl, kind: SpaceKind, archived: bool) -> Vec<Space> {
    let outcome = ctl.services().spaces().list();
    let mut found = match outcome {
        Ok(spaces) => spaces,
        Err(error) => {
            let code = crate::journal::space_code(&error);
            ctl.services().journal.record("space.list", Subject::App, code);
            Vec::new()
        }
    };
    found.retain(|space| space.kind == kind && space.archived == archived);
    found.sort_by(|one, other| one.name.key().cmp(other.name.key()));
    found
}

#[component]
pub fn SpaceList(kind: ReadSignal<SpaceKind>) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let kind = kind();
    let (title, one, empty) = match kind {
        SpaceKind::Study => ("Estudos", "estudo", "Nenhum estudo ainda."),
        SpaceKind::Project => ("Projetos", "projeto", "Nenhum projeto ainda."),
    };
    let mut name = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let active = sorted(ctl, kind, false);
    let archived = sorted(ctl, kind, true);
    rsx! {
        div { class: "page",
            h1 { "{title}" }
            form {
                class: "row",
                onsubmit: move |event| {
                    event.prevent_default();
                    let outcome = ctl.services().spaces().create(kind, &name.peek());
                    match outcome {
                        Ok(_) => {
                            name.set(String::new());
                            error.set(None);
                            ctl.changed();
                        }
                        Err(failure) => {
                            let code = crate::journal::space_code(&failure);
                            ctl.services().journal.record("space.create", Subject::App, code);
                            error.set(Some(space_message(&failure)));
                        }
                    }
                },
                input {
                    id: "new-space",
                    class: "grow",
                    aria_label: "Nome do novo {one}",
                    placeholder: "Nome do novo {one}",
                    value: "{name}",
                    onmounted: focus,
                    oninput: move |event| name.set(event.value()),
                }
                button { class: "primary", r#type: "submit", "Criar {one}" }
            }
            if let Some(message) = error() {
                div { class: "alert", role: "alert", p { "{message}" } }
            }
            if active.is_empty() {
                p { class: "muted", "{empty}" }
            }
            ul { class: "list", id: "spaces",
                for space in active {
                    li { key: "{space.id}",
                        button { class: "title", onclick: move |_| ctl.request(Action::Go(Screen::Space(space.id))),
                            "{space.name.as_str()}"
                        }
                    }
                }
            }
            if !archived.is_empty() {
                details {
                    summary { "Arquivados ({archived.len()})" }
                    ul { class: "list",
                        for space in archived {
                            li { key: "{space.id}",
                                span { class: "grow", "{space.name.as_str()}" }
                                if space.kind == SpaceKind::Study {
                                    button {
                                        onclick: move |_| ctl.request(Action::Go(Screen::Library(space.id))),
                                        "Livros"
                                    }
                                }
                                button {
                                    onclick: move |_| {
                                        let outcome = ctl.services().spaces().reactivate(space.id);
                                        ctl.space_failed("space.reactivate", Subject::Space(space.id), outcome);
                                    },
                                    "Reativar"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn Unavailable(title: String, text: String) -> Element {
    rsx! {
        div { class: "page",
            h1 { "{title}" }
            p { class: "muted", "{text}" }
        }
    }
}
