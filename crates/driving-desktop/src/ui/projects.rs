use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use dioxus_desktop::window;
use kernel::{NoteId, SpaceId};
use projects::{BrainState, Category, Health, ProjectError, Repository, web_address};
use time::OffsetDateTime;

use super::controller::focus;
use super::space::{Row, rows};
use super::{Action, Ctl, Screen};
use crate::journal::{Subject, project_code};
use crate::project_brain::{self, Choice};
use crate::wording::project_message;

fn done<T>(ctl: Ctl, operation: &'static str, space: SpaceId, outcome: Result<T, ProjectError>) -> Option<T> {
    match outcome {
        Ok(value) => {
            ctl.changed();
            Some(value)
        }
        Err(error) => {
            let services = ctl.services();
            services
                .journal
                .record(operation, Subject::Space(space), project_code(&error));
            ctl.warn(project_message(&error));
            None
        }
    }
}

fn day(ctl: Ctl, at: OffsetDateTime) -> String {
    let date = at.to_offset(ctl.services().clock.local_offset(at)).date();
    format!("{:02}/{:02}/{}", date.day(), u8::from(date.month()), date.year())
}

#[component]
pub(super) fn Board(id: SpaceId) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let moved = use_signal(|| None::<NoteId>);
    let chosen = use_signal(BTreeSet::<NoteId>::new);
    let columns = ctl.services().projects().board(id).unwrap_or_else(|error| {
        let services = ctl.services();
        services
            .journal
            .record("project.board", Subject::Space(id), project_code(&error));
        Vec::new()
    });
    let notes = rows(ctl, id);
    let states: BTreeMap<NoteId, BrainState> = project_brain::states(&ctl.services(), id)
        .unwrap_or_else(|_| {
            ctl.services()
                .journal
                .record("project.brain", Subject::Space(id), "failed");
            Vec::new()
        })
        .into_iter()
        .collect();
    rsx! {
        BrainSummary { space: id, states: states.clone(), chosen }
        div { id: "board",
            for column in columns {
                section { key: "{column.category:?}", id: "column-{slug(column.category)}",
                    h2 { "{column.category.name()} ({column.entries.len()})" }
                    if column.entries.is_empty() {
                        p { class: "muted", "Nada aqui." }
                    }
                    ul { class: "list",
                        for (note, done_at) in ordered(&notes, &column) {
                            BoardNote {
                                key: "{note.id}",
                                space: id,
                                category: column.category,
                                concluded: done_at.map(|at| day(ctl, at)),
                                state: states.get(&note.id).copied(),
                                note,
                                moved,
                                chosen,
                            }
                        }
                    }
                }
            }
        }
    }
}

fn record(ctl: Ctl, space: SpaceId, choice: Choice, mut chosen: Signal<BTreeSet<NoteId>>) {
    ctl.dismiss();
    match project_brain::record(&ctl.services(), space, &choice) {
        Ok(()) => {
            chosen.write().clear();
            ctl.inform("Gravado na busca.");
            ctl.changed();
            ctl.index(false);
        }
        Err(message) => {
            ctl.services()
                .journal
                .record("project.record", Subject::Space(space), "failed");
            ctl.warn(message);
        }
    }
}

#[component]
fn BrainSummary(space: SpaceId, states: BTreeMap<NoteId, BrainState>, chosen: Signal<BTreeSet<NoteId>>) -> Element {
    let ctl = use_context::<Ctl>();
    let different = states.values().filter(|state| **state != BrainState::UpToDate).count();
    let removed: Vec<NoteId> = states
        .iter()
        .filter(|(_, state)| **state == BrainState::Removed)
        .map(|(note, _)| *note)
        .collect();
    let trashed = if removed.is_empty() {
        Vec::new()
    } else {
        ctl.services().notes().trashed(space).unwrap_or_default()
    };
    let left: Vec<String> = removed
        .iter()
        .map(|id| {
            let found = trashed.iter().find(|note| note.id == *id);
            found.map_or_else(|| "nota excluída".to_owned(), |note| note.title.as_str().to_owned())
        })
        .collect();
    // A note that left after being picked is no longer a choice.
    let picked: Vec<NoteId> = chosen
        .read()
        .iter()
        .copied()
        .filter(|note| states.get(note).is_some_and(|state| *state != BrainState::Removed))
        .collect();
    let count = picked.len();
    rsx! {
        section { id: "brain",
            h2 { "Busca" }
            p { class: "muted",
                "Só entra na busca o que você grava aqui. Nada é enviado ao provedor e nenhum card é gerado." }
            p {
                if different == 0 {
                    "A busca está em dia com as notas."
                } else if different == 1 {
                    "1 nota diferente do que está na busca."
                } else {
                    "{different} notas diferentes do que está na busca."
                }
            }
            if !left.is_empty() {
                p { class: "muted",
                    "Saíram do projeto e continuam na busca: {left.join(\", \")}. Gravar o projeto inteiro as retira." }
            }
            div { class: "row",
                button {
                    disabled: count == 0,
                    onclick: move |_| record(ctl, space, Choice::Notes(picked.clone()), chosen),
                    "Gravar escolhidas ({count})"
                }
                button {
                    disabled: states.is_empty(),
                    onclick: move |_| record(ctl, space, Choice::Project, chosen),
                    "Gravar o projeto inteiro"
                }
            }
        }
    }
}

// Notes keep the order of the other lists, except that the latest conclusion comes first.
fn ordered(notes: &[Row], column: &projects::Column) -> Vec<(Row, Option<OffsetDateTime>)> {
    let mut found: Vec<_> = notes
        .iter()
        .filter_map(|note| {
            let entry = column.entries.iter().find(|entry| entry.note == note.id)?;
            Some((note.clone(), entry.done_at))
        })
        .collect();
    found.sort_by_key(|(_, done_at)| std::cmp::Reverse(*done_at));
    found
}

fn slug(category: Category) -> &'static str {
    match category {
        Category::Todo => "todo",
        Category::Done => "done",
        Category::Architecture => "architecture",
        Category::Pending => "pending",
        Category::General => "general",
    }
}

#[component]
fn BoardNote(
    space: SpaceId,
    category: Category,
    concluded: Option<String>,
    note: Row,
    moved: Signal<Option<NoteId>>,
    state: Option<BrainState>,
    chosen: Signal<BTreeSet<NoteId>>,
) -> Element {
    let ctl = use_context::<Ctl>();
    let mut kind = use_signal(|| category);
    let id = note.id;
    rsx! {
        li {
            input {
                r#type: "checkbox",
                aria_label: "Escolher {note.title}",
                checked: chosen.read().contains(&id),
                onchange: move |event| {
                    let mut chosen = chosen.write();
                    if event.checked() {
                        chosen.insert(id);
                    } else {
                        chosen.remove(&id);
                    }
                },
            }
            button {
                class: "title",
                onmounted: move |event| {
                    if *moved.peek() == Some(id) {
                        focus(event);
                    }
                },
                onclick: move |_| ctl.request(Action::Go(Screen::Note(id))),
                "{note.title}"
            }
            for tag in note.tags {
                span { class: "tag", "#{tag}" }
            }
            if note.by_tool {
                span { class: "badge", "criada por ferramenta" }
            }
            if let Some(date) = concluded {
                span { class: "muted", "Concluído em {date}" }
            }
            match state {
                Some(BrainState::UpToDate) => rsx! { span { class: "brain muted", "na busca" } },
                Some(BrainState::Changed) => rsx! { span { class: "brain badge", "alterada desde a gravação" } },
                _ => rsx! { span { class: "brain muted", "fora da busca" } },
            }
            select {
                aria_label: "Tipo de {note.title}",
                onchange: move |event| {
                    let picked = Category::ALL.into_iter().find(|one| slug(*one) == event.value());
                    kind.set(picked.unwrap_or(category));
                },
                for one in Category::ALL {
                    option { value: slug(one), selected: one == category, "{one.name()}" }
                }
            }
            if kind() != category {
                button {
                    onclick: move |_| {
                        moved.set(Some(id));
                        let outcome = ctl.services().projects().move_to(space, id, kind());
                        done(ctl, "project.move", space, outcome);
                    },
                    "Mover"
                }
            }
        }
    }
}

fn link(ctl: Ctl, space: SpaceId, folder: &str, remote: &str) -> bool {
    ctl.dismiss();
    // Explorer's "copy as path" wraps the path in quotes.
    let folder = PathBuf::from(folder.trim().trim_matches('"'));
    let outcome = ctl.services().projects().link(space, Some(&folder), Some(remote));
    done(ctl, "project.link", space, outcome).is_some()
}

#[component]
pub(super) fn Repositories(id: SpaceId) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let mut folder = use_signal(String::new);
    let mut remote = use_signal(String::new);
    let repositories = ctl.services().projects().repositories(id).unwrap_or_else(|error| {
        let services = ctl.services();
        services
            .journal
            .record("project.repositories", Subject::Space(id), project_code(&error));
        Vec::new()
    });
    rsx! {
        section { id: "repositories",
            h2 { "Repositórios ({repositories.len()})" }
            p { class: "muted", "O app só guarda a referência: nada é criado, alterado ou copiado do repositório." }
            if repositories.is_empty() {
                p { class: "muted", "Nenhum repositório ligado." }
            }
            ul { class: "list", id: "repos",
                for repository in repositories {
                    LinkedRepository { key: "{repository.link.id}", space: id, repository }
                }
            }
            form {
                class: "row",
                onsubmit: move |event| {
                    event.prevent_default();
                    if link(ctl, id, &folder.peek(), &remote.peek()) {
                        folder.set(String::new());
                        remote.set(String::new());
                    }
                },
                input {
                    id: "repo-folder",
                    class: "grow",
                    aria_label: "Pasta do repositório",
                    placeholder: "Pasta do repositório",
                    value: "{folder}",
                    oninput: move |event| folder.set(event.value()),
                }
                button {
                    r#type: "button",
                    onclick: move |_| {
                        spawn_forever(async move {
                            let dialog = rfd::AsyncFileDialog::new().set_parent(&*window().window);
                            if let Some(chosen) = dialog.pick_folder().await {
                                folder.set(chosen.path().display().to_string());
                            }
                        });
                    },
                    "Escolher pasta…"
                }
                input {
                    id: "repo-remote",
                    class: "grow",
                    aria_label: "Endereço remoto",
                    placeholder: "Endereço remoto (opcional)",
                    value: "{remote}",
                    oninput: move |event| remote.set(event.value()),
                }
                button { r#type: "submit", "Ligar repositório" }
            }
        }
    }
}

fn open_folder(ctl: Ctl, space: SpaceId, folder: PathBuf) {
    ctl.dismiss();
    let services = ctl.services();
    if (services.projects.open_folder)(&folder).is_err() {
        services
            .journal
            .record("project.open_folder", Subject::Space(space), "failed");
        ctl.warn("Não foi possível abrir a pasta.");
        // The folder may have gone since the list was drawn.
        ctl.changed();
    }
}

#[component]
fn LinkedRepository(space: SpaceId, repository: ReadSignal<Repository>) -> Element {
    let ctl = use_context::<Ctl>();
    let Repository { link, health } = repository();
    let id = link.id;
    let folder = link.folder.clone();
    let web = link.remote.as_deref().and_then(web_address).map(str::to_owned);
    rsx! {
        li {
            div { class: "grow repo",
                if let Some(folder) = &link.folder {
                    div { "{folder.display()}" }
                }
                if let Some(remote) = &link.remote {
                    div { class: "muted", "{remote}" }
                }
                if health == Health::RemoteOnly {
                    div { class: "muted", "Sem pasta: o servidor MCP não o reconhece por pasta." }
                }
            }
            if health == Health::Broken {
                span { class: "badge broken", "ligação quebrada" }
            }
            if let Some(folder) = folder.filter(|_| health == Health::Available) {
                button { onclick: move |_| open_folder(ctl, space, folder.clone()), "Abrir pasta" }
            }
            if let Some(address) = web {
                button {
                    onclick: move |_| {
                        if webbrowser::open(&address).is_err() {
                            ctl.warn("Não foi possível abrir o endereço no navegador.");
                        }
                    },
                    "Abrir endereço"
                }
            }
            button {
                onclick: move |_| {
                    let outcome = ctl.services().projects().unlink(space, id);
                    done(ctl, "project.unlink", space, outcome);
                },
                "Desligar"
            }
        }
    }
}
