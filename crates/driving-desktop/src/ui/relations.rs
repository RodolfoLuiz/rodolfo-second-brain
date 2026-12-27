use brain::Authorship;
use dioxus::prelude::*;

use super::controller::focus;
use super::{Action, Ctl, Screen};
use crate::relations::{Item, Target, relations};

impl Ctl {
    pub(super) fn show_relations(mut self, item: Item) {
        self.related.set(Some(item));
        self.request(Action::Go(Screen::Relations));
    }

    fn follow_relation(mut self, target: Target) {
        match target {
            Target::Item(item) => self.show_relations(item),
            Target::Classes(study) => self.request(Action::Go(Screen::Classes(study))),
            Target::Excerpt { space, book, cfi } => {
                self.jump.set(Some(cfi));
                self.request(Action::Go(Screen::Book(space, book)));
            }
        }
    }

    pub(super) fn leave_relations(self) {
        let screen = match self.related.peek().as_ref() {
            Some(Item::Note(note)) => Screen::Note(*note),
            Some(Item::Book { space, .. }) => Screen::Library(*space),
            Some(Item::Tag { space, .. } | Item::Concept { space, .. }) => Screen::Space(*space),
            None => Screen::Studies,
        };
        self.request(Action::Go(screen));
    }
}

fn authorship(authorship: Authorship) -> &'static str {
    match authorship {
        Authorship::User => "feita por você",
        Authorship::Llm => "extraída por LLM",
    }
}

#[component]
pub fn RelationsView() -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let Some(item) = ctl.related.read().clone() else {
        return rsx! {};
    };
    let services = ctl.services();
    let found = relations(&services, &item);
    let name = move |id| {
        let space = ctl.services().spaces.find(id).ok().flatten();
        space.map(|space| space.name.as_str().to_owned()).unwrap_or_default()
    };
    let heading = match item {
        Item::Note(_) => "Relações da nota",
        Item::Tag { .. } => "Relações da tag",
        Item::Book { .. } => "Relações do livro",
        Item::Concept { .. } => "Relações do conceito",
    };
    rsx! {
        div { class: "page", id: "relations", key: "{item:?}",
            button { class: "link", onmounted: focus, onclick: move |_| ctl.leave_relations(), "← Voltar" }
            match found {
                Ok(found) => rsx! {
                    h1 { "{heading}: {found.title}" }
                    p { class: "muted", "Em {name(found.space)} e nos espaços ligados a ele." }
                    if let Item::Note(note) = item {
                        button { onclick: move |_| ctl.request(Action::Go(Screen::Note(note))), "Abrir a nota" }
                    }
                    if found.related.is_empty() {
                        p { id: "no-relations", "Nenhuma relação." }
                    }
                    ul { class: "list", id: "related",
                        for (index, one) in found.related.into_iter().enumerate() {
                            li { key: "{index}", class: "result",
                                p { class: "where",
                                    span { class: "muted kind", "{one.kind}" }
                                    if let Some(target) = one.target {
                                        button { class: "link name", onclick: move |_| ctl.follow_relation(target.clone()), "{one.label}" }
                                    } else {
                                        span { class: "name", "{one.label}" }
                                    }
                                }
                                p { class: "where muted",
                                    span { class: "badge space", "{name(one.space)}" }
                                    span { class: "badge authorship", "{authorship(one.authorship)}" }
                                    span { class: "origin", "{one.origin}" }
                                }
                            }
                        }
                    }
                },
                Err(reason) => rsx! {
                    h1 { "{heading}" }
                    p { role: "alert", class: "problem", "Não foi possível ler as relações: {reason}." }
                },
            }
        }
    }
}
