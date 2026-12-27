use dioxus::prelude::*;
use kernel::{SourceRef, SpaceId};
use time::OffsetDateTime;

use super::{Action, Ctl, Screen};

#[derive(Clone, PartialEq)]
pub enum Target {
    Note(kernel::NoteId),
    Excerpt(kernel::Sha256, String),
}

#[derive(Clone, PartialEq)]
pub struct Origin {
    pub label: String,
    pub target: Option<Target>,
    pub flag: Option<&'static str>,
}

fn missing(label: &str) -> Origin {
    Origin {
        label: label.to_owned(),
        target: None,
        flag: Some("origem excluída"),
    }
}

pub fn origin(ctl: Ctl, space: SpaceId, source: &SourceRef, since: Option<OffsetDateTime>) -> Origin {
    match source {
        SourceRef::Note { note } => match ctl.services().notes().open(*note) {
            Ok(found) if found.space == space => Origin {
                label: format!("nota “{}”", found.title.as_str()),
                target: Some(Target::Note(*note)),
                flag: since
                    .is_some_and(|since| found.updated_at > since)
                    .then_some("origem alterada"),
            },
            _ => missing("nota"),
        },
        SourceRef::EpubExcerpt { book, cfi } => {
            let shelf = ctl.services().library.reading().shelf(space).unwrap_or_default();
            match shelf.into_iter().find(|one| one.book.sha256 == *book) {
                Some(found) => Origin {
                    label: format!("trecho de “{}”", found.title().as_str()),
                    target: Some(Target::Excerpt(*book, cfi.as_str().to_owned())),
                    flag: None,
                },
                None => missing("livro"),
            }
        }
        SourceRef::Class { .. } => Origin {
            label: "aula".to_owned(),
            target: None,
            flag: None,
        },
        SourceRef::Repository { .. } => Origin {
            label: "repositório".to_owned(),
            target: None,
            flag: None,
        },
    }
}

impl Ctl {
    fn open_origin(mut self, space: SpaceId, target: Target) {
        match target {
            Target::Note(note) => self.request(Action::Go(Screen::Note(note))),
            Target::Excerpt(book, cfi) => {
                self.jump.set(Some(cfi));
                self.request(Action::Go(Screen::Book(space, book)));
            }
        }
    }
}

#[component]
pub fn OriginLine(space: SpaceId, origin: Origin, about: String) -> Element {
    let ctl = use_context::<Ctl>();
    rsx! {
        span { class: "origin",
            "Origem: "
            if let Some(target) = origin.target.clone() {
                button {
                    r#type: "button",
                    class: "link",
                    aria_label: "Abrir a origem de {about}: {origin.label}",
                    onclick: move |_| ctl.open_origin(space, target.clone()),
                    "{origin.label}"
                }
            } else {
                "{origin.label}"
            }
            if let Some(flag) = origin.flag {
                span { class: "badge", "{flag}" }
            }
        }
    }
}
