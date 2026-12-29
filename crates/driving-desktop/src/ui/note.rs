use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use dioxus_desktop::window;
use notes::Author;

use super::{Action, Ctl, Screen};
use crate::messages::ViewMode;
use crate::relations::Item;

#[component]
pub fn NoteHead() -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let Some(editor) = ctl.editor() else {
        return rsx! {};
    };
    let draft = editor.draft;
    let space = draft.space;
    let id = draft.id;
    let name = ctl.services().spaces.find(space).ok().flatten();
    let name = name.map(|space| space.name.as_str().to_owned()).unwrap_or_default();
    let status = if draft.conflict {
        "Conflito: não salvo"
    } else if editor.error.is_some() {
        "Não salvo"
    } else if draft.is_dirty() {
        "Salvando…"
    } else {
        "Salvo"
    };
    let preview = editor.mode == ViewMode::Preview;
    let beside = matches!(ctl.screen(), Screen::Beside { .. });
    let more = rsx! {
        button { onclick: move |_| choose_image(ctl), "Anexar imagem…" }
        button { onclick: move |_| ctl.request(Action::SaveTemplate), "Salvar como modelo" }
        button { id: "note-relations", onclick: move |_| ctl.show_relations(Item::Note(id)), "Relações" }
        button { class: "danger", onclick: move |_| ctl.request(Action::Trash), "Mover para a lixeira" }
    };
    rsx! {
        header { class: "note-head",
            div { class: "row",
                if !beside {
                    button { class: "link", onclick: move |_| ctl.request(Action::Go(Screen::Space(space))), "← {name}" }
                }
                span { class: "grow" }
                if draft.author == Author::Tool {
                    span { class: "badge", id: "author", "criada por ferramenta" }
                }
                span { class: "muted", id: "status", role: "status", "{status}" }
            }
            div { class: "row",
                input {
                    id: "note-title",
                    class: "title",
                    aria_label: "Título da nota",
                    value: "{draft.current.title}",
                    oninput: move |event| ctl.edit_title(event.value()),
                }
            }
            div { class: "row",
                input {
                    id: "note-tags",
                    class: "grow",
                    aria_label: "Tags, separadas por vírgula",
                    placeholder: "Tags, separadas por vírgula",
                    value: "{draft.current.tags}",
                    oninput: move |event| ctl.edit_tags(event.value()),
                }
                button { id: "toggle-mode", title: "Ctrl+E", onclick: move |_| ctl.toggle_mode(),
                    if preview { "Editar" } else { "Visualizar" }
                }
                if beside {
                    details { class: "more",
                        summary { "Mais" }
                        div { class: "row", {more} }
                    }
                } else {
                    {more}
                }
            }
            if !beside {
            p { class: "muted",
                kbd { "Ctrl+E" }
                " visualizar · "
                kbd { "Ctrl+S" }
                " salvar agora · "
                kbd { "Ctrl+Enter" }
                " seguir ligação · "
                kbd { "Ctrl+P" }
                " localizar · "
                kbd { "Esc" }
                " voltar"
            }
            }
            if draft.conflict {
                div { class: "alert", role: "alert", id: "conflict",
                    p { "Esta nota foi alterada por outra gravação. Seu texto continua na tela. Escolha o que fazer; nenhuma das opções apaga texto." }
                    div { class: "row",
                        button { onclick: move |_| ctl.request(Action::Resolve { overwrite: false }), "Guardar o meu texto em uma nota nova" }
                        button { onclick: move |_| ctl.request(Action::Resolve { overwrite: true }), "Usar o meu texto e guardar o outro em uma nota nova" }
                    }
                }
            } else if let Some(error) = editor.error.filter(|_| ctl.blocked().is_none()) {
                div { class: "alert", role: "alert", id: "save-error",
                    p { "A nota não foi salva. {error} O texto continua na tela." }
                    div { class: "row",
                        button { onclick: move |_| { ctl.save(); }, "Tentar de novo" }
                    }
                }
            }
        }
    }
}

fn choose_image(ctl: Ctl) {
    spawn_forever(async move {
        let dialog = rfd::AsyncFileDialog::new()
            .set_parent(&*window().window)
            .add_filter("Imagens", &["png", "jpg", "jpeg", "gif", "webp"]);
        for file in dialog.pick_files().await.unwrap_or_default() {
            match std::fs::read(file.path()) {
                Ok(bytes) => ctl.attach_file(&file.file_name(), &bytes),
                Err(_) => ctl.warn("Não foi possível ler o arquivo escolhido."),
            }
        }
    });
}

#[component]
pub fn NoteFoot() -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let Some(editor) = ctl.editor() else {
        return rsx! {};
    };
    let id = editor.draft.id;
    let services = ctl.services();
    let notes = services.notes();
    let backlinks = notes.backlinks(id).unwrap_or_default();
    let links = notes.links(id).unwrap_or_default();
    let homonyms: Vec<_> = links
        .into_iter()
        .filter_map(|link| link.target)
        .flat_map(|target| target.homonyms)
        .collect();
    let beside = matches!(ctl.screen(), Screen::Beside { .. });
    if beside && backlinks.is_empty() && homonyms.is_empty() {
        return rsx! {};
    }
    rsx! {
        footer { class: "note-foot",
            div { class: "row", id: "backlinks",
                span { class: "muted", "Citada por:" }
                if backlinks.is_empty() {
                    span { class: "muted", "nenhuma nota" }
                }
                for note in backlinks {
                    button { key: "{note.id}", class: "link", onclick: move |_| ctl.request(Action::Go(Screen::Note(note.id))),
                        "{note.title.as_str()}"
                    }
                }
            }
            if !homonyms.is_empty() {
                div { class: "row",
                    span { class: "muted", "Outras notas com o mesmo título de uma ligação:" }
                    for note in homonyms {
                        button { key: "{note.id}", class: "link", onclick: move |_| ctl.request(Action::Go(Screen::Note(note.id))),
                            "{note.title.as_str()}"
                        }
                    }
                }
            }
        }
    }
}
