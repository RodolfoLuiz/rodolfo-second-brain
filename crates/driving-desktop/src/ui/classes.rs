use classes::{Assignment, ClassError, ClassView};
use dioxus::prelude::*;
use kernel::{ClassId, SpaceId};

use super::beside::Pick;
use super::calendar::{Progress, use_calendar};
use super::controller::focus;
use super::{Action, Ctl, Screen};
use crate::backup_host::Cloud;
use crate::journal::{Subject, class_code};
use crate::wording::{class_message, class_time};

fn done<T>(ctl: Ctl, operation: &'static str, study: SpaceId, outcome: Result<T, ClassError>) -> Option<T> {
    match outcome {
        Ok(value) => {
            ctl.changed();
            Some(value)
        }
        Err(error) => {
            let services = ctl.services();
            services
                .journal
                .record(operation, Subject::Space(study), class_code(&error));
            ctl.warn(class_message(&error));
            None
        }
    }
}

fn space_name(ctl: Ctl, id: SpaceId) -> String {
    let found = ctl.services().spaces.find(id).ok().flatten();
    found.map_or_else(String::new, |space| space.name.as_str().to_owned())
}

#[component]
pub fn Classes(id: ReadSignal<SpaceId>) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let id = id();
    let state = use_calendar(ctl);
    let name = space_name(ctl, id);
    let views = ctl.services().classes().list(id).unwrap_or_else(|error| {
        let services = ctl.services();
        services
            .journal
            .record("class.list", Subject::Space(id), class_code(&error));
        Vec::new()
    });
    let counts = ctl.services().library.reading().class_counts(id).unwrap_or_default();
    let marks = move |class: ClassId| counts.get(&class).copied().unwrap_or_default();
    // What still happens comes first; the past follows, latest first.
    let now = ctl.services().clock.now_utc();
    let (coming, mut past): (Vec<ClassView>, Vec<ClassView>) = views.into_iter().partition(|view| view.event.end > now);
    past.reverse();
    let empty = coming.is_empty() && past.is_empty();
    let busy = state.working.is_some();
    rsx! {
        div { class: "page",
            div { class: "row",
                h1 { class: "grow", "Aulas de {name}" }
                button { onmounted: focus, onclick: move |_| ctl.request(Action::Go(Screen::Space(id))),
                    "Voltar ao estudo" }
            }
            div { id: "class-connection",
                match state.link {
                    Cloud::Connected => rsx! {
                        div { class: "row",
                            button { disabled: busy, onclick: move |_| ctl.calendar_host().refresh(), "Atualizar agora" }
                            button { onclick: move |_| ctl.request(Action::Go(Screen::Calendar)), "Escolher agendas" }
                            if let Some(updated) = &state.updated {
                                span { class: "muted", "Última leitura: {updated}" }
                            }
                        }
                    },
                    Cloud::Reconnect => rsx! {
                        p { "A autorização da agenda expirou. As aulas já lidas e as notas continuam aqui." }
                        div { class: "row",
                            button { class: "primary", disabled: busy, onclick: move |_| ctl.calendar_host().connect(),
                                "Reconectar" }
                        }
                    },
                    _ => rsx! {
                        p { class: "muted", "A agenda não está conectada." }
                        div { class: "row",
                            button { onclick: move |_| ctl.request(Action::Go(Screen::Calendar)), "Conectar a agenda" }
                        }
                    },
                }
            }
            Progress { state: state.clone() }
            Rules { id }
            h2 { "Aulas" }
            if empty {
                p { class: "muted", "Nenhuma aula corresponde às regras deste estudo." }
            }
            div { id: "class-list",
                ul { class: "list",
                    for view in coming {
                        Class { key: "{view.event.id}", study: id, marks: marks(view.event.id), view }
                    }
                }
                if !past.is_empty() {
                    h3 { "Anteriores" }
                    ul { class: "list",
                        for view in past {
                            Class { key: "{view.event.id}", study: id, marks: marks(view.event.id), view }
                        }
                    }
                }
            }
        }
    }
}

fn add_rule(ctl: Ctl, study: SpaceId, prefix: &str) -> bool {
    ctl.dismiss();
    let outcome = ctl.services().classes().add_rule(study, prefix);
    done(ctl, "class.add_rule", study, outcome).is_some()
}

#[component]
fn Rules(id: SpaceId) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let mut prefix = use_signal(String::new);
    let rules = ctl.services().classes().caught(id).unwrap_or_default();
    rsx! {
        h2 { "Regras por título" }
        p { class: "muted",
            "Entra no estudo a aula cujo título começa com o texto da regra, sem diferenciar maiúsculas. Emojis e símbolos antes do título não atrapalham." }
        div { id: "rules",
            ul { class: "list",
                for (rule, events) in rules {
                    li { key: "{rule.prefix}",
                        details { class: "grow",
                            summary {
                                "“{rule.prefix}” · "
                                if events.len() == 1 { "1 aula" } else { "{events.len()} aulas" }
                            }
                            ul {
                                for event in events {
                                    li { key: "{event.id}", "{event.title} · {class_time(ctl.services().clock.as_ref(), &event)}" }
                                }
                            }
                        }
                        button {
                            aria_label: "Remover a regra {rule.prefix}",
                            onclick: move |_| {
                                let outcome = ctl.services().classes().remove_rule(id, &rule.prefix);
                                done(ctl, "class.remove_rule", id, outcome);
                            },
                            "Remover"
                        }
                    }
                }
            }
        }
        form {
            class: "row",
            onsubmit: move |event| {
                event.prevent_default();
                if add_rule(ctl, id, &prefix.peek()) {
                    prefix.set(String::new());
                }
            },
            input {
                id: "new-rule",
                class: "grow",
                aria_label: "Começo do título",
                placeholder: "Começo do título, por exemplo ML",
                value: "{prefix}",
                oninput: move |event| prefix.set(event.value()),
            }
            button { r#type: "submit", "Adicionar regra" }
        }
    }
}

#[component]
fn Class(study: SpaceId, view: ReadSignal<ClassView>, marks: usize) -> Element {
    let ctl = use_context::<Ctl>();
    let ClassView { event, assignment } = view();
    let class = event.id;
    let title = event.title.clone();
    let label = if event.note.is_some() {
        format!("Abrir nota de {title}")
    } else {
        format!("Anotar {title}")
    };
    let conflict = match assignment {
        Assignment::Conflict(all) => all,
        Assignment::Study(_) => Vec::new(),
    };
    rsx! {
        li {
            span { class: "muted", "{class_time(ctl.services().clock.as_ref(), &event)}" }
            span { class: "grow repo", "{event.title}" }
            if event.removed {
                span { class: "badge broken", "removida da agenda" }
            }
            if marks > 0 {
                span { class: "badge", if marks == 1 { "1 marcação" } else { "{marks} marcações" } }
            }
            if conflict.is_empty() {
                button {
                    id: "with-book-{class}",
                    aria_label: "Abrir {title} com livro",
                    onclick: move |_| ctl.pick(study, Pick::Book(class), format!("with-book-{class}")),
                    "Abrir com livro"
                }
                button {
                    aria_label: "{label}",
                    onclick: move |_| {
                        let outcome = ctl.services().classes().open_note(class);
                        if let Some(note) = done(ctl, "class.open_note", study, outcome) {
                            ctl.request(Action::Go(Screen::Note(note)));
                        }
                    },
                    if event.note.is_some() { "Abrir nota" } else { "Anotar" }
                }
            } else {
                div { class: "row choose",
                    span { class: "muted", "Corresponde a mais de um estudo:" }
                    for other in conflict {
                        button {
                            key: "{other}",
                            aria_label: "Usar em {space_name(ctl, other)} para {title}",
                            onclick: move |_| {
                                let outcome = ctl.services().classes().choose(class, other);
                                done(ctl, "class.choose", study, outcome);
                            },
                            "Usar em {space_name(ctl, other)}"
                        }
                    }
                }
            }
        }
    }
}
