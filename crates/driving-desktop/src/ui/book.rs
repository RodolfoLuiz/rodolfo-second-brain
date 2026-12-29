use std::collections::BTreeMap;

use dioxus::prelude::*;
use kernel::ClassId;
use reading::{Annotation, Color, Confirmation, Mark};

use super::beside::{Pick, class_button};
use super::controller::focus;
use super::reading::{MAX_QUERY_CHARS, Panel, Reader, SPACINGS, Status, WIDTHS};
use super::{Ctl, Screen};
use crate::reader::anchors::Lost;
use crate::reader::messages::Layout;
use crate::wording::kind_name;

const SHOWN_QUOTE: usize = 220;

pub fn clipped(text: &str) -> String {
    let mut short: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if short.chars().count() > SHOWN_QUOTE {
        short = short.chars().take(SHOWN_QUOTE).chain("…".chars()).collect();
    }
    short
}

pub fn kind_code(mark: Mark) -> &'static str {
    match mark {
        Mark::Highlight(Color::Yellow) => "yellow",
        Mark::Highlight(Color::Green) => "green",
        Mark::Highlight(Color::Blue) => "blue",
        Mark::Highlight(Color::Pink) => "pink",
        Mark::Underline => "underline",
        Mark::Bookmark => "bookmark",
    }
}

#[component]
pub fn BookView() -> Element {
    let ctl = use_context::<Ctl>();
    let classes = use_memo(move || {
        ctl.watch_data();
        ctl.class_names()
    });
    let Some(reader) = ctl.reader() else {
        return rsx! {};
    };
    let beside = matches!(ctl.screen(), Screen::Beside { .. });
    let space = reader.space;
    let title = reader.title.clone();
    let chapter = reader.chapter.clone();
    let percent = (reader.fraction * 100.0).round() as u32;
    let panel = reader.panel;
    let bookmarked = !reader.bookmarks.is_empty();
    let pressed = |one: Panel| if panel == one { "true" } else { "false" };
    rsx! {
        div { class: "reader",
            if !reader.focus {
            header { class: "reader-bar",
                if beside {
                    button {
                        id: "show-menu",
                        aria_expanded: if ctl.menu_open() { "true" } else { "false" },
                        onclick: move |_| ctl.toggle_menu(),
                        "Menu"
                    }
                }
                button { class: "link", id: "back-to-books", onclick: move |_| ctl.leave_book(space), "← Livros" }
                div { class: "reader-title",
                    h1 { "{title}" }
                    p { class: "muted", id: "chapter", "{chapter}" }
                }
                span { class: "muted", id: "progress", aria_label: "Progresso", "{percent}%" }
                if !beside {
                    button { id: "with-class", onclick: move |_| ctl.pick(space, Pick::Class, "with-class"), "Estudar com uma aula" }
                }
                button {
                    aria_expanded: pressed(Panel::Contents),
                    title: "Sumário (T)",
                    onclick: move |_| ctl.toggle_panel(Panel::Contents),
                    "Sumário"
                }
                button {
                    aria_expanded: pressed(Panel::Search),
                    title: "Buscar no livro (Ctrl+F)",
                    onclick: move |_| ctl.toggle_panel(Panel::Search),
                    "Buscar"
                }
                button {
                    aria_expanded: pressed(Panel::Marks),
                    title: "Marcações (M)",
                    onclick: move |_| ctl.toggle_panel(Panel::Marks),
                    "Marcações"
                }
                if !reader.read_only {
                    button {
                        id: "bookmark",
                        aria_pressed: if bookmarked { "true" } else { "false" },
                        title: "Marcar a página (B)",
                        onclick: move |_| ctl.toggle_bookmark(),
                        if bookmarked { "Página marcada" } else { "Marcar página" }
                    }
                }
                button {
                    aria_expanded: pressed(Panel::Text),
                    title: "Rolagem, largura e espaço entre linhas",
                    onclick: move |_| ctl.toggle_panel(Panel::Text),
                    "Texto"
                }
                button { aria_label: "Diminuir a letra", title: "Diminuir a letra (-)", onclick: move |_| ctl.change_book_text_size(false), "A−" }
                button { aria_label: "Aumentar a letra", title: "Aumentar a letra (+)", onclick: move |_| ctl.change_book_text_size(true), "A+" }
                button { title: "Esconder o menu e as barras (F11; Esc volta)", onclick: move |_| ctl.toggle_focus_mode(), "Foco" }
            }
            }
            if reader.read_only && !reader.focus {
                p { class: "reader-note muted", "Estudo arquivado: só leitura. A posição e as marcações não mudam." }
            }
            if reader.status == Status::Failed {
                div { class: "alert", role: "alert",
                    p { "Não foi possível exibir este livro. O arquivo guardado continua intacto." }
                }
            }
            div { class: "reader-body",
                if reader.status == Status::Loading {
                    p { class: "reader-wait", role: "status", id: "opening", "Abrindo o livro…" }
                }
                if panel != Panel::Closed {
                    aside { class: "panel",
                        match panel {
                            Panel::Contents => contents(ctl, &reader),
                            Panel::Search => rsx! { SearchPanel {} },
                            Panel::Marks => marks(ctl, &reader, &classes.read()),
                            Panel::Text => text(ctl),
                            Panel::Closed => rsx! {},
                        }
                    }
                }
                iframe {
                    id: "reader-frame",
                    title: "Texto do livro",
                    "sandbox": "allow-scripts allow-same-origin",
                    onmounted: move |_| ctl.connect_reader(),
                }
            }
            {dialogs(ctl, &reader)}
        }
    }
}

fn text(ctl: Ctl) -> Element {
    let layout = ctl.book_layout();
    let choose = move |event: Event<FormData>, change: fn(&mut Layout, u16)| {
        if let Ok(value) = event.value().parse() {
            let mut layout = ctl.book_layout();
            change(&mut layout, value);
            ctl.set_book_layout(layout);
        }
    };
    rsx! {
        h2 { "Texto" }
        fieldset { id: "book-mode",
            legend { "Modo de leitura" }
            for (scrolled, label) in [(true, "Rolagem contínua"), (false, "Páginas")] {
                label { key: "{label}", class: "row",
                    input {
                        r#type: "radio",
                        name: "book-mode",
                        checked: layout.scrolled == scrolled,
                        onmounted: move |event| {
                            if ctl.book_layout().scrolled == scrolled {
                                focus(event);
                            }
                        },
                        onchange: move |_| ctl.set_book_layout(Layout { scrolled, ..ctl.book_layout() }),
                    }
                    "{label}"
                }
            }
        }
        label { class: "field",
            "Largura do texto"
            select {
                id: "book-width",
                onchange: move |event| choose(event, |layout, value| layout.width = value),
                for (value, label) in WIDTHS {
                    option { key: "{value}", value: "{value}", selected: layout.width == value, "{label}" }
                }
            }
        }
        label { class: "field",
            "Espaço entre linhas"
            select {
                id: "book-spacing",
                onchange: move |event| choose(event, |layout, value| layout.spacing = value),
                for (value, label) in SPACINGS {
                    option { key: "{value}", value: "{value}", selected: layout.spacing == value, "{label}" }
                }
            }
        }
    }
}

fn contents(ctl: Ctl, reader: &Reader) -> Element {
    let entries = reader.toc.clone();
    let chapter = reader.chapter.clone();
    rsx! {
        h2 { "Sumário" }
        if entries.is_empty() {
            p { class: "muted", "Este livro não tem sumário." }
        }
        ul { class: "toc", id: "toc",
            for (index, entry) in entries.into_iter().enumerate() {
                li { key: "{index}",
                    button {
                        class: "link",
                        style: "padding-left: {4 + u32::from(entry.depth) * 14}px",
                        aria_current: if entry.label == chapter { "true" } else { "false" },
                        onmounted: move |event| {
                            if index == 0 {
                                focus(event);
                            }
                        },
                        onclick: move |_| ctl.go_to_entry(entry.target.clone()),
                        "{entry.label}"
                    }
                }
            }
        }
    }
}

#[component]
fn SearchPanel() -> Element {
    let ctl = use_context::<Ctl>();
    let Some(reader) = ctl.reader() else {
        return rsx! {};
    };
    let search = reader.search;
    let mut query = use_signal(|| search.query.clone());
    let count = search.hits.len();
    rsx! {
        h2 { "Buscar no livro" }
        form {
            class: "row",
            onsubmit: move |event| {
                event.prevent_default();
                ctl.search_book(&query.peek());
            },
            input {
                id: "book-search",
                class: "grow",
                aria_label: "Texto a procurar no livro",
                maxlength: "{MAX_QUERY_CHARS}",
                value: "{query}",
                onmounted: focus,
                oninput: move |event| query.set(event.value()),
            }
            button { r#type: "submit", "Procurar" }
        }
        if search.running {
            div { class: "row", role: "status", id: "searching",
                span { class: "muted", "Procurando… {search.percent}%" }
                button { onclick: move |_| ctl.cancel_search(), "Cancelar" }
            }
        }
        if search.done {
            p { class: "muted", role: "status", id: "search-summary",
                if count == 0 {
                    "Nada encontrado."
                } else if search.truncated {
                    "Mostrando os primeiros {count} resultados."
                } else {
                    "{count} resultado(s)."
                }
            }
        }
        ul { class: "hits", id: "hits",
            for (index, (chapter, hit)) in search.hits.into_iter().enumerate() {
                li { key: "{index}",
                    button {
                        class: "hit",
                        onclick: move |_| ctl.go_to_excerpt(hit.cfi.clone()),
                        span { class: "muted", "{chapter}" }
                        span {
                            "{hit.before}"
                            mark { "{hit.found}" }
                            "{hit.after}"
                        }
                    }
                }
            }
        }
    }
}

fn marks(ctl: Ctl, reader: &Reader, classes: &BTreeMap<ClassId, String>) -> Element {
    let listed = reader.listed();
    rsx! {
        h2 { "Marcações" }
        if listed.is_empty() {
            p { class: "muted", "Nenhuma marcação neste livro." }
            if !reader.read_only {
                p { class: "muted", "Selecione um trecho para realçar, sublinhar ou anotar." }
            }
        }
        ul { class: "marks", id: "marks",
            for annotation in listed {
                {item(ctl, reader, annotation, classes)}
            }
        }
    }
}

fn item(ctl: Ctl, reader: &Reader, annotation: Annotation, classes: &BTreeMap<ClassId, String>) -> Element {
    let id = annotation.id;
    let mark = annotation.mark;
    let lost = reader.lost.get(&id).copied();
    let placed = reader.places.contains_key(&id);
    let editing = reader.note.as_ref().filter(|note| note.id == id).cloned();
    let read_only = reader.read_only;
    let class = annotation
        .class
        .map(|class| classes.get(&class).map_or("outra aula", String::as_str));
    let class = class_button(ctl, reader.space, id, "book", class, read_only);
    let quote = clipped(annotation.anchor.quote());
    let chapter = annotation.anchor.chapter().to_owned();
    let note = annotation.note.as_ref().map(|note| note.as_str().to_owned());
    let selected = if reader.selected == Some(id) { "true" } else { "false" };
    let status = editing.as_ref().map(|draft| {
        if draft.conflict {
            "Conflito: não salvo"
        } else if reader.note_error.is_some() {
            "Não salvo"
        } else if draft.is_dirty() {
            "Salvando…"
        } else {
            "Salvo"
        }
    });
    let error = reader.note_error.clone();
    rsx! {
        li { key: "{id}", class: "mark-item", aria_current: selected,
            p { class: "mark-kind",
                span { class: "chip {kind_code(mark)}", aria_hidden: "true" }
                "{kind_name(mark)}"
                if !chapter.is_empty() {
                    span { class: "muted", " · {chapter}" }
                }
            }
            if !quote.is_empty() {
                blockquote { "{quote}" }
            }
            match lost {
                Some(Lost::Missing) => rsx! {
                    p { class: "lost", "Sem posição no livro: o trecho não foi encontrado." }
                },
                Some(Lost::Ambiguous) => rsx! {
                    p { class: "lost", "Sem posição no livro: o trecho aparece mais de uma vez e não dá para saber qual é." }
                },
                None => rsx! {},
            }
            if let Some(draft) = editing {
                textarea {
                    id: "mark-note",
                    aria_label: "Nota deste trecho",
                    rows: "6",
                    value: "{draft.text}",
                    onmounted: focus,
                    oninput: move |event| ctl.edit_mark_note(event.value()),
                }
                div { class: "row",
                    span { class: "muted grow", role: "status", id: "note-status", {status.unwrap_or_default()} }
                    {class.clone()}
                    button { onclick: move |_| ctl.close_mark_note(), "Concluir" }
                }
                if draft.conflict {
                    div { class: "alert", role: "alert",
                        p { "Esta nota foi alterada por outra gravação. Juntar mantém os dois textos." }
                        div { class: "row", button { onclick: move |_| ctl.merge_note(), "Juntar os dois textos" } }
                    }
                } else if let Some(error) = error {
                    div { class: "alert", role: "alert", id: "note-error",
                        p { "A nota não foi salva. {error} O texto continua na tela." }
                        div { class: "row", button { onclick: move |_| { ctl.save(); }, "Tentar de novo" } }
                    }
                }
            } else {
                if let Some(note) = note.as_deref() {
                    p { class: "mark-note", "{note}" }
                }
                div { class: "row",
                    if placed {
                        button { onclick: move |_| ctl.go_to_mark(id), "Ir ao trecho" }
                    }
                    {class}
                    if !read_only {
                        button { onclick: move |_| ctl.open_mark_note(id),
                            if note.is_some() { "Editar nota" } else { "Anotar" }
                        }
                        if mark != Mark::Bookmark {
                            select {
                                aria_label: "Cor ou estilo",
                                onchange: move |event| {
                                    let chosen = match event.value().as_str() {
                                        "yellow" => Mark::Highlight(Color::Yellow),
                                        "green" => Mark::Highlight(Color::Green),
                                        "blue" => Mark::Highlight(Color::Blue),
                                        "pink" => Mark::Highlight(Color::Pink),
                                        "underline" => Mark::Underline,
                                        _ => return,
                                    };
                                    ctl.restyle(id, chosen);
                                },
                                for (code, name) in [("yellow", "Amarelo"), ("green", "Verde"), ("blue", "Azul"), ("pink", "Rosa"), ("underline", "Sublinhado")] {
                                    option { key: "{code}", value: "{code}", selected: kind_code(mark) == code, "{name}" }
                                }
                            }
                        }
                        button { class: "danger", onclick: move |_| ctl.ask_to_remove(id), "Remover" }
                    }
                }
            }
        }
    }
}

fn dialogs(ctl: Ctl, reader: &Reader) -> Element {
    let external = reader.external.clone();
    let confirm = reader.confirm_remove;
    rsx! {
        if let Some(url) = external {
            div { class: "overlay", role: "dialog", aria_label: "Abrir endereço externo", id: "external",
                p { "Este link do livro leva para fora do app. Abrir no navegador?" }
                p { class: "address", "{url}" }
                div { class: "row",
                    button { onmounted: focus, onclick: move |_| ctl.close_external(), "Cancelar" }
                    button { onclick: move |_| ctl.open_external(), "Abrir no navegador" }
                }
            }
        }
        if let Some(id) = confirm {
            div { class: "overlay", role: "alertdialog", aria_label: "Remover marcação com nota", id: "confirm-remove",
                p { "Esta marcação tem uma nota. Remover apaga a marcação e a nota." }
                div { class: "row",
                    button { onmounted: focus, onclick: move |_| ctl.keep_mark(), "Manter" }
                    button { class: "danger", onclick: move |_| ctl.remove_mark(id, Confirmation::DeleteNote), "Remover as duas" }
                }
            }
        }
    }
}
