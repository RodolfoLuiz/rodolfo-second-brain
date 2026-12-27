use std::path::PathBuf;

use cards::Scope;
use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use dioxus_desktop::window;
use kernel::{NoteId, SpaceId, TemplateId};
use notes::{Author, BuiltinTemplate, ExportError, NoteDraft, NoteError, Overwrite, TemplateRef};
use spaces::{Space, SpaceKind};

use super::cards::due_today;
use super::controller::focus;
use super::projects::{Board, Repositories};
use super::sync::drafts_waiting;
use super::{Action, Ctl, Screen};
use crate::export::{ExportFailure, export_space};
use crate::journal::{Subject, note_code, reading_code};
use crate::wording::{note_message, reading_message};

#[derive(Clone, PartialEq)]
pub(super) struct Row {
    pub id: NoteId,
    pub title: String,
    pub tags: Vec<String>,
    pub by_tool: bool,
}

pub(super) fn rows(ctl: Ctl, space: SpaceId) -> Vec<Row> {
    let services = ctl.services();
    let mut notes = services.notes.in_space(space).unwrap_or_else(|_| {
        services.journal.record("note.list", Subject::Space(space), "storage");
        Vec::new()
    });
    notes.retain(|note| !note.is_trashed());
    notes.sort_by_key(|note| std::cmp::Reverse(note.updated_at));
    notes
        .into_iter()
        .map(|note| Row {
            id: note.id,
            title: note.title.as_str().to_owned(),
            tags: note.tags.iter().map(|tag| tag.as_str().to_owned()).collect(),
            by_tool: note.author == Author::Tool,
        })
        .collect()
}

fn create(ctl: Ctl, space: SpaceId, title: &str, template: &str) -> bool {
    let services = ctl.services();
    let notes = services.notes();
    let chosen = match template {
        "" => None,
        "my-notes" => Some(TemplateRef::Builtin(BuiltinTemplate::MyNotes)),
        "exercises" => Some(TemplateRef::Builtin(BuiltinTemplate::Exercises)),
        id => id.parse::<TemplateId>().ok().map(TemplateRef::Custom),
    };
    let outcome = match chosen {
        Some(template) => notes.create_from_template(space, title, template),
        None => notes.create(
            space,
            NoteDraft {
                title,
                ..NoteDraft::default()
            },
        ),
    };
    match ctl.note_failed("note.create", Subject::Space(space), outcome) {
        Some(note) => {
            ctl.request(Action::Go(Screen::Note(note.id)));
            true
        }
        None => false,
    }
}

#[component]
pub fn SpaceView(id: ReadSignal<SpaceId>) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let id = id();
    let Some(space) = ctl.services().spaces.find(id).ok().flatten() else {
        return rsx! { div { class: "page", p { "Espaço não encontrado." } } };
    };
    let mut title = use_signal(String::new);
    let mut template = use_signal(String::new);
    let templates = ctl.services().notes().templates(id).unwrap_or_default();
    let notes = rows(ctl, id);
    let books = match space.kind {
        SpaceKind::Study => ctl
            .services()
            .library
            .reading()
            .shelf(id)
            .map_or(0, |shelf| shelf.len()),
        SpaceKind::Project => 0,
    };
    let classes = match space.kind {
        SpaceKind::Study => ctl.services().classes().list(id).map_or(0, |found| found.len()),
        SpaceKind::Project => 0,
    };
    let (card_count, due) = match space.kind {
        SpaceKind::Study => (
            ctl.services().cards().list(id).map_or(0, |cards| cards.len()),
            due_today(ctl, id),
        ),
        SpaceKind::Project => (0, 0),
    };
    let kind = match space.kind {
        SpaceKind::Study => "Estudo",
        SpaceKind::Project => "Projeto",
    };
    rsx! {
        div { class: "page",
            h1 { "{space.name.as_str()}" }
            p { class: "muted", "{kind}" }
            if space.kind == SpaceKind::Study {
                div { class: "row",
                    button {
                        id: "books",
                        title: "Ctrl+L",
                        onclick: move |_| ctl.request(Action::Go(Screen::Library(id))),
                        "Livros ({books})"
                    }
                    if !space.archived {
                        button {
                            id: "classes",
                            onclick: move |_| ctl.request(Action::Go(Screen::Classes(id))),
                            "Aulas ({classes})"
                        }
                        button {
                            id: "cards",
                            onclick: move |_| ctl.request(Action::Go(Screen::Cards(id))),
                            "Cards ({card_count})"
                        }
                        button {
                            id: "review",
                            disabled: due == 0,
                            onclick: move |_| ctl.request(Action::Go(Screen::Session(Scope::Study(id)))),
                            "Revisar ({due})"
                        }
                        button { onclick: move |_| ctl.request(Action::Go(Screen::Stats(id))), "Estatísticas" }
                        button { id: "memory-model", onclick: move |_| ctl.request(Action::Go(Screen::Memory(id))),
                            "Modelo de memória" }
                        button { onclick: move |_| ctl.request(Action::Go(Screen::Sync(id))), "Gerar cards" }
                        button { onclick: move |_| ctl.request(Action::Go(Screen::Drafts(id))), "Rascunhos ({drafts_waiting(ctl, id)})" }
                    }
                }
            }
            if space.archived {
                p { "Este espaço está arquivado. Reative-o para ver e editar o conteúdo." }
                button {
                    onmounted: focus,
                    onclick: move |_| {
                        let outcome = ctl.services().spaces().reactivate(id);
                        ctl.space_failed("space.reactivate", Subject::Space(id), outcome);
                    },
                    "Reativar"
                }
            } else {
                form {
                    class: "row",
                    onsubmit: move |event| {
                        event.prevent_default();
                        if create(ctl, id, &title.peek(), &template.peek()) {
                            title.set(String::new());
                        }
                    },
                    input {
                        id: "new-note",
                        class: "grow",
                        aria_label: "Título da nova nota",
                        placeholder: "Título da nova nota",
                        value: "{title}",
                        onmounted: move |event| {
                            ctl.new_note_field(event.data());
                            focus(event);
                        },
                        oninput: move |event| title.set(event.value()),
                    }
                    select {
                        id: "template",
                        aria_label: "Modelo",
                        onchange: move |event| template.set(event.value()),
                        option { value: "", "Em branco" }
                        option { value: "my-notes", "{BuiltinTemplate::MyNotes.name()}" }
                        option { value: "exercises", "{BuiltinTemplate::Exercises.name()}" }
                        for custom in &templates {
                            option { key: "{custom.id}", value: "{custom.id}", "{custom.name.as_str()}" }
                        }
                    }
                    button { class: "primary", r#type: "submit", "Criar nota" }
                }
                p { class: "muted",
                    kbd { "Ctrl+N" }
                    " nova nota · "
                    kbd { "Ctrl+P" }
                    " localizar pelo título · "
                    kbd { "Esc" }
                    " voltar"
                }
                if space.kind == SpaceKind::Project {
                    Board { key: "{id}", id }
                    Repositories { id }
                } else {
                    if notes.is_empty() {
                        p { class: "muted", "Nenhuma nota ainda." }
                    }
                    ul { class: "list", id: "notes",
                        for note in notes {
                            li { key: "{note.id}",
                                button { class: "title", onclick: move |_| ctl.request(Action::Go(Screen::Note(note.id))),
                                    "{note.title}"
                                }
                                for tag in note.tags {
                                    span { class: "tag", "#{tag}" }
                                }
                                if note.by_tool {
                                    span { class: "badge", "criada por ferramenta" }
                                }
                            }
                        }
                    }
                }
                Trash { id }
                Links { id }
                Templates { id }
                Export { id }
                Manage { space: SpaceIdentity::from(space) }
            }
        }
    }
}

#[component]
fn Trash(id: SpaceId) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let trashed = ctl.services().notes().trashed(id).unwrap_or_default();
    rsx! {
        details { id: "trash",
            summary { "Lixeira ({trashed.len()})" }
            p { class: "muted", "Notas excluídas podem ser recuperadas por 30 dias." }
            ul { class: "list",
                for note in trashed {
                    li { key: "{note.id}",
                        span { class: "grow", "{note.title.as_str()}" }
                        button {
                            onclick: move |_| {
                                let outcome = ctl.services().notes().restore(note.id);
                                ctl.note_failed("note.restore", Subject::Note(note.id), outcome);
                            },
                            "Restaurar"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Links(id: SpaceId) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let mut chosen = use_signal(|| None::<SpaceId>);
    let services = ctl.services();
    let linked = services.spaces.linked(id).unwrap_or_default();
    let mut others = services.spaces().list().unwrap_or_default();
    others.retain(|other| other.id != id && !other.archived && linked.iter().all(|one| one.id != other.id));
    others.sort_by(|one, other| one.name.key().cmp(other.name.key()));
    let selected = chosen().filter(|id| others.iter().any(|other| other.id == *id));
    let selected = selected.or_else(|| others.first().map(|other| other.id));
    rsx! {
        details { id: "links",
            summary { "Ligações com outros espaços ({linked.len()})" }
            p { class: "muted", "Um espaço só alcança o conteúdo dos que estão ligados diretamente a ele." }
            ul { class: "list",
                for other in linked {
                    li { key: "{other.id}",
                        span { class: "grow", "{other.name.as_str()}" }
                        span { class: "tag", {kind_name(other.kind)} }
                        button {
                            onclick: move |_| {
                                let outcome = ctl.services().spaces().unlink(id, other.id);
                                ctl.space_failed("space.unlink", Subject::Space(id), outcome);
                            },
                            "Desligar"
                        }
                    }
                }
            }
            if let Some(target) = selected {
                div { class: "row",
                    select {
                        aria_label: "Espaço a ligar",
                        onchange: move |event| chosen.set(event.value().parse().ok()),
                        for other in others {
                            option { key: "{other.id}", value: "{other.id}", selected: other.id == target,
                                "{other.name.as_str()} ({kind_name(other.kind)})"
                            }
                        }
                    }
                    button {
                        onclick: move |_| {
                            let outcome = ctl.services().spaces().link(id, target);
                            ctl.space_failed("space.link", Subject::Space(id), outcome);
                        },
                        "Ligar"
                    }
                }
            }
        }
    }
}

fn kind_name(kind: SpaceKind) -> &'static str {
    match kind {
        SpaceKind::Study => "estudo",
        SpaceKind::Project => "projeto",
    }
}

#[component]
fn Templates(id: SpaceId) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let templates = ctl.services().notes().templates(id).unwrap_or_default();
    rsx! {
        details { id: "templates",
            summary { "Modelos deste espaço ({templates.len()})" }
            p { class: "muted",
                "“Minhas notas” e “Exercícios” vêm com o app. Para criar outro, abra uma nota e use “Salvar como modelo”."
            }
            ul { class: "list",
                for template in templates {
                    li { key: "{template.id}",
                        span { class: "grow", "{template.name.as_str()}" }
                        button {
                            class: "danger",
                            onclick: move |_| {
                                let outcome = ctl.services().notes().delete_template(id, template.id);
                                ctl.note_failed("template.delete", Subject::Space(id), outcome);
                            },
                            "Excluir modelo"
                        }
                    }
                }
            }
        }
    }
}

fn default_folder() -> String {
    let profile = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
    profile
        .join("Documents")
        .join("rodolfo-second-brain-exportacao")
        .display()
        .to_string()
}

fn export(ctl: Ctl, id: SpaceId, folder: &str, overwrite: Overwrite, mut confirm: Signal<Option<usize>>) {
    confirm.set(None);
    ctl.dismiss();
    let folder = PathBuf::from(folder.trim());
    if !folder.is_absolute() {
        ctl.warn("Informe o caminho completo da pasta de exportação.");
        return;
    }
    let services = ctl.services();
    let target = (services.export_target)(folder.clone());
    let outcome = export_space(&services.notes(), &services.library, id, target.as_ref(), overwrite);
    let (code, message) = match outcome {
        Ok(report) => {
            let books = match report.documents {
                0 => String::new(),
                files => format!(" e {files} arquivo(s) de marcações de livros"),
            };
            ctl.inform(format!(
                "Exportação concluída: {} nota(s), {} imagem(ns){books} em {}.",
                report.notes,
                report.images,
                folder.display()
            ));
            return;
        }
        Err(ExportFailure::Notes(NoteError::Export(ExportError::WouldOverwrite(paths)))) => {
            confirm.set(Some(paths.0.len()));
            return;
        }
        Err(ExportFailure::Notes(error)) => (note_code(&error), note_message(&error)),
        Err(ExportFailure::Books(error)) => (reading_code(&error), reading_message(&error)),
    };
    services.journal.record("note.export", Subject::Space(id), code);
    ctl.warn(message);
}

#[component]
fn Export(id: SpaceId) -> Element {
    let ctl = use_context::<Ctl>();
    let mut folder = use_signal(default_folder);
    let mut confirm = use_signal(|| None::<usize>);
    rsx! {
        details { id: "export",
            summary { "Exportar para Markdown" }
            div { class: "row",
                input {
                    id: "export-folder",
                    class: "grow",
                    aria_label: "Pasta de destino",
                    value: "{folder}",
                    oninput: move |event| {
                        confirm.set(None);
                        folder.set(event.value());
                    },
                }
                button {
                    onclick: move |_| {
                        spawn_forever(async move {
                            let dialog = rfd::AsyncFileDialog::new().set_parent(&*window().window);
                            if let Some(chosen) = dialog.pick_folder().await {
                                confirm.set(None);
                                folder.set(chosen.path().display().to_string());
                            }
                        });
                    },
                    "Escolher pasta…"
                }
                button { onclick: move |_| export(ctl, id, &folder.peek(), Overwrite::Refuse, confirm), "Exportar" }
            }
            if let Some(files) = confirm() {
                div { class: "alert", role: "alert",
                    p { "A pasta já tem {files} arquivo(s) que seriam substituídos." }
                    div { class: "row",
                        button {
                            class: "danger",
                            onclick: move |_| export(ctl, id, &folder.peek(), Overwrite::Confirmed, confirm),
                            "Substituir arquivos"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Manage(space: ReadSignal<SpaceIdentity>) -> Element {
    let ctl = use_context::<Ctl>();
    let SpaceIdentity(space) = space();
    let id = space.id;
    let mut name = use_signal(|| space.name.as_str().to_owned());
    rsx! {
        details { id: "manage",
            summary { "Renomear ou arquivar" }
            form {
                class: "row",
                onsubmit: move |event| {
                    event.prevent_default();
                    let outcome = ctl.services().spaces().rename(id, &name.peek());
                    ctl.space_failed("space.rename", Subject::Space(id), outcome);
                },
                input {
                    class: "grow",
                    aria_label: "Nome do espaço",
                    value: "{name}",
                    oninput: move |event| name.set(event.value()),
                }
                button { r#type: "submit", "Renomear" }
            }
            p { class: "muted", "Arquivar não apaga nada; o espaço pode ser reativado." }
            button {
                onclick: move |_| {
                    let outcome = ctl.services().spaces().archive(id);
                    if ctl.space_failed("space.archive", Subject::Space(id), outcome).is_some() {
                        let back = ctl.module();
                        ctl.request(Action::Go(back));
                    }
                },
                "Arquivar"
            }
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct SpaceIdentity(Space);

impl From<Space> for SpaceIdentity {
    fn from(space: Space) -> Self {
        Self(space)
    }
}

#[component]
pub fn QuickOpen() -> Element {
    let ctl = use_context::<Ctl>();
    match ctl.quick() {
        Some(space) => rsx! { Finder { space } },
        None => rsx! {},
    }
}

#[component]
fn Finder(space: SpaceId) -> Element {
    let ctl = use_context::<Ctl>();
    let mut query = use_signal(String::new);
    let services = ctl.services();
    let name = services.spaces.find(space).ok().flatten();
    let name = name.map(|space| space.name.as_str().to_owned()).unwrap_or_default();
    let found = services.notes().quick_open(space, &query()).unwrap_or_default();
    let first = found.first().map(|note| note.id);
    rsx! {
        div { class: "overlay", role: "dialog", aria_label: "Localizar nota",
            form {
                onsubmit: move |event| {
                    event.prevent_default();
                    if let Some(id) = first {
                        ctl.request(Action::Go(Screen::Note(id)));
                    }
                },
                input {
                    id: "quick-open",
                    aria_label: "Parte do título",
                    placeholder: "Localizar nota em {name}",
                    value: "{query}",
                    onmounted: focus,
                    oninput: move |event| query.set(event.value()),
                }
                button { r#type: "submit", hidden: true, "Abrir" }
            }
            if found.is_empty() {
                p { class: "muted", "Nenhuma nota com esse trecho no título." }
            }
            ul { class: "list", id: "found",
                for note in found {
                    li { key: "{note.id}",
                        button { class: "title", onclick: move |_| ctl.request(Action::Go(Screen::Note(note.id))),
                            "{note.title.as_str()}"
                        }
                    }
                }
            }
            p { class: "muted",
                kbd { "Enter" }
                " abre a primeira · "
                kbd { "Esc" }
                " fecha"
            }
        }
    }
}
