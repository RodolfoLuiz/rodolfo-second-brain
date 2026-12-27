use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use dioxus_desktop::window;
use kernel::SpaceId;
use reading::{ShelfBook, SpaceState};

use super::controller::focus;
use super::{Action, Boot, Ctl, Screen};
use crate::journal::{Subject, reading_code};
use crate::reader::import::{Imported, Outcome, import};
use crate::reader::serve::ORIGIN;
use crate::wording::reading_message;

#[derive(Clone)]
pub struct Importing {
    pub space: SpaceId,
    pub total: usize,
    pub current: String,
    pub results: Vec<Imported>,
    pub running: bool,
    cancel: Arc<AtomicBool>,
}

enum Progress {
    Reading(String),
    Done(Imported),
    Finished,
}

impl Ctl {
    // Files are read and inspected away from the window thread.
    pub fn import_books(mut self, space: SpaceId, paths: Vec<PathBuf>) {
        if paths.is_empty() || (self.importing.peek().as_ref()).is_some_and(|importing| importing.running) {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.importing.set(Some(Importing {
            space,
            total: paths.len(),
            current: String::new(),
            results: Vec::new(),
            running: true,
            cancel: Arc::clone(&cancel),
        }));
        let library = self.services().library.clone();
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        std::thread::spawn(move || {
            for path in paths {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let _ = sender.send(Progress::Reading(name));
                let _ = sender.send(Progress::Done(import(&library.reading(), space, &path)));
            }
            let _ = sender.send(Progress::Finished);
        });
        spawn_forever(async move {
            while let Some(progress) = receiver.recv().await {
                if let Progress::Done(Imported {
                    outcome: Outcome::Refused { code, .. },
                    ..
                }) = &progress
                {
                    self.services()
                        .journal
                        .record("book.import", Subject::Space(space), code);
                }
                if let Some(importing) = self.importing.write().as_mut() {
                    match progress {
                        Progress::Reading(name) => importing.current = name,
                        Progress::Done(result) => importing.results.push(result),
                        Progress::Finished => importing.running = false,
                    }
                }
                self.changed();
            }
        });
    }

    pub fn cancel_import(self) {
        if let Some(importing) = self.importing.peek().as_ref() {
            importing.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn dismiss_import(mut self) {
        self.importing.set(None);
    }
}

fn choose(ctl: Ctl, space: SpaceId, picked: Option<PathBuf>) {
    if let Some(list) = picked {
        let paths = std::fs::read_to_string(list).unwrap_or_default();
        ctl.import_books(space, paths.lines().map(PathBuf::from).collect());
        return;
    }
    spawn_forever(async move {
        let dialog = rfd::AsyncFileDialog::new()
            .set_parent(&*window().window)
            .add_filter("Livros EPUB", &["epub"]);
        let files = dialog.pick_files().await.unwrap_or_default();
        ctl.import_books(space, files.iter().map(|file| file.path().to_owned()).collect());
    });
}

#[component]
pub fn Shelf(space: SpaceId) -> Element {
    let ctl = use_context::<Ctl>();
    let picked = use_context::<Boot>().picked;
    ctl.watch_data();
    let services = ctl.services();
    let name = services.spaces.find(space).ok().flatten();
    let name = name.map(|space| space.name.as_str().to_owned()).unwrap_or_default();
    let read_only = services
        .library
        .studies
        .state(space)
        .is_ok_and(|state| state == SpaceState::ArchivedStudy);
    let (books, failure) = match services.library.reading().shelf(space) {
        Ok(books) => (books, None),
        Err(error) => {
            services
                .journal
                .record("book.list", Subject::Space(space), reading_code(&error));
            (Vec::new(), Some(reading_message(&error)))
        }
    };
    let importing = (ctl.importing)().filter(|importing| importing.space == space);
    let running = importing.as_ref().is_some_and(|importing| importing.running);
    rsx! {
        div { class: "page library",
            button { class: "link", onclick: move |_| ctl.request(Action::Go(Screen::Space(space))), "← {name}" }
            h1 { "Livros" }
            if read_only {
                p { class: "muted", "Estudo arquivado: os livros abrem só para leitura." }
            } else {
                div { class: "row",
                    button {
                        id: "add-books",
                        class: "primary",
                        disabled: running,
                        onmounted: focus,
                        onclick: move |_| choose(ctl, space, picked.clone()),
                        "Adicionar livros…"
                    }
                }
            }
            if let Some(importing) = importing {
                {report(ctl, &importing)}
            }
            if let Some(failure) = failure {
                div { class: "alert", role: "alert", p { "{failure}" } }
            } else if books.is_empty() {
                p { "Nenhum livro neste estudo." }
                if !read_only {
                    p { class: "muted",
                        "Adicione arquivos EPUB sem DRM, um ou vários de uma vez. O app guarda uma cópia própria: o arquivo original pode ser movido ou apagado."
                    }
                }
            }
            ul { class: "shelf", id: "shelf",
                for held in books {
                    Card { key: "{held.book.sha256}", held: ShelfEntry(held) }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct ShelfEntry(ShelfBook);

#[component]
fn Card(held: ReadSignal<ShelfEntry>) -> Element {
    let ctl = use_context::<Ctl>();
    let ShelfEntry(held) = held();
    let space = held.study.space;
    let book = held.book.sha256;
    let title = held.title().as_str().to_owned();
    let authors = held
        .book
        .authors
        .iter()
        .map(|author| author.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    rsx! {
        li {
            button {
                class: "book",
                aria_label: "{title}",
                onclick: move |_| ctl.request(Action::Go(Screen::Book(space, book))),
                if held.book.cover.is_some() {
                    img { class: "cover", alt: "", src: "{ORIGIN}/capa/{book}" }
                } else {
                    span { class: "cover blank", "{title}" }
                }
                span { class: "book-title", "{title}" }
                if !authors.is_empty() {
                    span { class: "muted authors", "{authors}" }
                }
            }
        }
    }
}

fn report(ctl: Ctl, importing: &Importing) -> Element {
    let done = importing.results.len();
    let next = (done + 1).min(importing.total);
    let total = importing.total;
    let current = importing.current.clone();
    let results = importing.results.clone();
    let running = importing.running;
    rsx! {
        section { class: "import", id: "import", aria_label: "Importação",
            if running {
                div { class: "row", role: "status",
                    span { "Importando {next} de {total}: {current}" }
                    button { onclick: move |_| ctl.cancel_import(), "Cancelar" }
                }
            } else {
                div { class: "row", role: "status",
                    span { "Importação encerrada: {done} de {total} arquivo(s)." }
                    button { onclick: move |_| ctl.dismiss_import(), "Fechar" }
                }
            }
            ul { class: "list", id: "import-results",
                for (index, result) in results.into_iter().enumerate() {
                    li { key: "{index}", class: if matches!(result.outcome, Outcome::Refused { .. }) { "refused" } else { "" },
                        span { class: "grow", "{result.file}: {result.message()}" }
                    }
                }
            }
        }
    }
}
