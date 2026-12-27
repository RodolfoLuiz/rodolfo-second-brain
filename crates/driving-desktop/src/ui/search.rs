use std::time::Instant;

use brain::Found;
use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use kernel::SpaceId;
use spaces::Space;

use super::Ctl;
use super::background::off;
use super::controller::focus;
use super::origin::{OriginLine, origin};
use crate::journal::{Subject, space_code};
use crate::search::Without;
use crate::wording::space_message;

const SNIPPET: usize = 280;
const LEAD: usize = 80;

#[derive(Clone, Copy, PartialEq)]
enum Meaning {
    Pending,
    Used,
    Without(Without),
}

#[derive(Clone)]
struct Answer {
    found: Vec<Found>,
    meaning: Meaning,
}

#[derive(Clone, Default)]
pub struct SearchState {
    space: Option<SpaceId>,
    question: String,
    answer: Option<Answer>,
    // The answer to an earlier question is dropped when it arrives.
    sequence: u64,
    // The list does not move while the cursor or the focus is on it.
    pointed: bool,
    focused: bool,
}

impl SearchState {
    pub(super) fn asked(&self) -> (String, Option<SpaceId>) {
        (self.question.clone(), self.space)
    }
}

impl Ctl {
    pub(super) fn release_idle_model(self) {
        let assistant = self.services().assistant.clone();
        if !self.indexing_now() && assistant.model_lease.expired(Instant::now()) {
            std::thread::spawn(move || assistant.embedder.release());
        }
    }

    fn ask(mut self, space: SpaceId) {
        let (question, sequence) = {
            let mut state = self.search.write();
            state.sequence += 1;
            state.answer = None;
            state.pointed = false;
            state.focused = false;
            (state.question.clone(), state.sequence)
        };
        if question.trim().is_empty() {
            return;
        }
        let scope = match self.services().spaces().search_scope(space) {
            Ok(scope) => scope,
            Err(error) => {
                let services = self.services();
                services
                    .journal
                    .record("brain.search", Subject::Space(space), space_code(&error));
                self.warn(space_message(&error));
                return;
            }
        };
        let assistant = self.services().assistant.clone();
        spawn_forever(async move {
            let stale = move |ctl: Ctl| ctl.search.peek().sequence != sequence;
            let words = {
                let (assistant, scope, question) = (assistant.clone(), scope.clone(), question.clone());
                off(move || assistant.find_words(&scope, &question)).await
            };
            if stale(self) {
                return;
            }
            let Some(Ok(found)) = words else {
                self.search_failed(space);
                return;
            };
            self.search.write().answer = Some(Answer {
                found,
                meaning: Meaning::Pending,
            });
            let both = off(move || assistant.find_meaning(&scope, &question)).await;
            if stale(self) {
                return;
            }
            let mut state = self.search.write();
            let held = state.pointed || state.focused;
            let Some(answer) = state.answer.as_mut() else {
                return;
            };
            match both {
                Some(Ok(Ok(found))) => {
                    answer.found = if held {
                        kept_in_place(&answer.found, found)
                    } else {
                        found
                    };
                    answer.meaning = Meaning::Used;
                }
                Some(Ok(Err(reason))) => answer.meaning = Meaning::Without(reason),
                _ => answer.meaning = Meaning::Without(Without::Failure),
            }
        });
    }

    fn search_failed(self, space: SpaceId) {
        let services = self.services();
        services.journal.record("brain.search", Subject::Space(space), "failed");
        self.warn("A busca falhou ao ler o índice no banco de dados.");
    }
}

// What is on screen stays where it is, and what only the meaning found comes after.
fn kept_in_place(shown: &[Found], found: Vec<Found>) -> Vec<Found> {
    let mut list = shown.to_vec();
    let new = found
        .into_iter()
        .filter(|one| shown.iter().all(|old| old.chunk.id != one.chunk.id));
    list.extend(new);
    list
}

fn status(meaning: Meaning) -> &'static str {
    match meaning {
        Meaning::Pending => "Resultados por palavras. Calculando o significado da pergunta…",
        Meaning::Used => "Busca por palavras e por significado.",
        Meaning::Without(Without::Model) => {
            "Só por palavras: a busca por significado está indisponível porque o modelo não está instalado. Ele pode \
             ser baixado em Configurações."
        }
        Meaning::Without(Without::Index) => {
            "Só por palavras: o conteúdo ainda não foi indexado para a busca por significado."
        }
        Meaning::Without(Without::PreviousModel) => {
            "Só por palavras: o modelo que indexou o conteúdo não está mais no computador. A busca por significado \
             volta quando a indexação com o modelo novo terminar."
        }
        Meaning::Without(Without::Failure) => "Só por palavras: a busca por significado falhou.",
    }
}

fn snippet(body: &str, question: &str) -> String {
    let letters: Vec<char> = body.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
    let lower = |c: &char| c.to_lowercase().next().unwrap_or(*c);
    let haystack: Vec<char> = letters.iter().map(lower).collect();
    let first = brain::terms(question)
        .iter()
        .filter_map(|term| {
            let needle: Vec<char> = term.chars().map(|c| lower(&c)).collect();
            haystack.windows(needle.len()).position(|window| window == needle)
        })
        .min()
        .unwrap_or(0);
    let start = first.saturating_sub(LEAD).min(letters.len().saturating_sub(SNIPPET));
    let end = letters.len().min(start + SNIPPET);
    let mut text: String = letters[start..end].iter().collect();
    if start > 0 {
        text.insert(0, '…');
    }
    if end < letters.len() {
        text.push('…');
    }
    text
}

#[component]
pub fn SearchView() -> Element {
    let mut ctl = use_context::<Ctl>();
    ctl.watch_data();
    use_hook(move || {
        let assistant = ctl.services().assistant.clone();
        std::thread::spawn(move || assistant.warm_up());
    });
    let spaces: Vec<Space> = ctl.services().spaces().list().unwrap_or_default();
    let mut active: Vec<Space> = spaces.iter().filter(|space| !space.archived).cloned().collect();
    active.sort_by(|one, other| one.name.key().cmp(other.name.key()));
    let state = ctl.search.read().clone();
    let chosen = state
        .space
        .filter(|id| active.iter().any(|space| space.id == *id))
        .or_else(|| active.first().map(|space| space.id));
    let name = move |id: SpaceId| {
        let found = spaces.iter().find(|space| space.id == id);
        found.map_or_else(String::new, |space| space.name.as_str().to_owned())
    };
    rsx! {
        div { class: "page", id: "search",
            h1 { "Busca" }
            if let Some(space) = chosen {
                form {
                    class: "row",
                    onsubmit: move |event| {
                        event.prevent_default();
                        ctl.ask(space);
                    },
                    input {
                        id: "search-question",
                        class: "grow",
                        aria_label: "O que procurar",
                        placeholder: "O que procurar",
                        value: "{state.question}",
                        onmounted: focus,
                        oninput: move |event| ctl.search.write().question = event.value(),
                    }
                    select {
                        id: "search-space",
                        aria_label: "Buscar em",
                        onchange: move |event| {
                            if let Ok(space) = event.value().parse::<SpaceId>() {
                                ctl.search.write().space = Some(space);
                                ctl.ask(space);
                            }
                        },
                        for one in active {
                            option { key: "{one.id}", value: "{one.id}", selected: one.id == space, "{one.name.as_str()}" }
                        }
                    }
                    button { class: "primary", r#type: "submit", "Buscar" }
                }
                p { class: "muted", "A busca inclui os espaços ligados a este." }
                button { class: "link", id: "open-evaluation", onclick: move |_| ctl.open_evaluation(), "Avaliação da busca" }
            } else {
                p { class: "muted", "Crie um estudo ou projeto para ter onde buscar." }
            }
            if let Some(answer) = state.answer {
                p { id: "search-status", class: "muted", role: "status", "{status(answer.meaning)}" }
                if answer.found.is_empty() {
                    p { id: "search-empty", "Nada encontrado." }
                }
                ol { class: "list", id: "search-results",
                    onmouseenter: move |_| ctl.search.write().pointed = true,
                    onmouseleave: move |_| ctl.search.write().pointed = false,
                    onfocusin: move |_| ctl.search.write().focused = true,
                    onfocusout: move |_| ctl.search.write().focused = false,
                    for found in answer.found {
                        li { key: "{found.chunk.id}", class: "result",
                            h2 {
                                "{found.chunk.title}"
                                for heading in found.chunk.headings.iter() {
                                    " › {heading}"
                                }
                            }
                            p { class: "excerpt", "{snippet(&found.chunk.body, &state.question)}" }
                            p { class: "where",
                                span { class: "badge space", "{name(found.chunk.space)}" }
                                OriginLine {
                                    space: found.chunk.space,
                                    origin: origin(ctl, found.chunk.space, &found.chunk.source, None),
                                    about: found.chunk.title.clone(),
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
