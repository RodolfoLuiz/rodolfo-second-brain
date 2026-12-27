use std::time::Instant;

use cards::{CardError, Presentation, Rating, Scope};
use dioxus::prelude::*;
use kernel::SpaceId;
use spaces::SpaceKind;
use time::OffsetDateTime;

use super::controller::focus;
use super::{Action, Ctl, Screen};
use crate::frame::Shown;
use crate::journal::{Subject, card_code};
use crate::messages::HostMessage;
use crate::review::{Stopwatch, interval_text, minutes_text};
use crate::wording::card_message;

#[derive(Clone, PartialEq)]
pub struct Current {
    space: SpaceId,
    presentation: Presentation,
    revealed: bool,
    watch: Stopwatch,
}

#[derive(Clone, PartialEq)]
pub struct Session {
    scope: Scope,
    back: Screen,
    current: Option<Current>,
    remaining: usize,
    next_step_at: Option<OffsetDateTime>,
    // Remounts the buttons, so that each new card takes the focus again.
    turn: u64,
}

impl Ctl {
    pub(super) fn start_session(mut self, scope: Scope, back: Screen) {
        self.session.set(Some(Session {
            scope,
            back,
            current: None,
            remaining: 0,
            next_step_at: None,
            turn: 0,
        }));
        self.next_card();
    }

    pub(super) fn end_session(mut self) {
        if self.session.peek().is_none() {
            return;
        }
        self.session.set(None);
        self.shown.read().set(None);
        self.send(HostMessage::HideCard);
    }

    pub(super) fn leave_session(self) {
        let back = self.session.peek().as_ref().map(|session| session.back);
        if let Some(back) = back {
            self.request(Action::Go(back));
        }
    }

    fn card_failed(self, operation: &'static str, subject: Subject, error: &CardError) {
        self.services().journal.record(operation, subject, card_code(error));
        self.warn(card_message(error));
    }

    pub(super) fn next_card(self) {
        let Some(scope) = self.session.peek().as_ref().map(|session| session.scope) else {
            return;
        };
        let queue = match self.services().cards().queue(scope) {
            Ok(queue) => queue,
            Err(error) => {
                self.card_failed("card.queue", Subject::App, &error);
                Default::default()
            }
        };
        let remaining = queue.items.len();
        let current = queue.items.first().and_then(|item| self.present(item.space, item.unit));
        self.show(current, remaining, queue.next_step_at);
    }

    fn present(self, space: SpaceId, unit: cards::UnitId) -> Option<Current> {
        match self.services().cards().present(space, unit) {
            Ok(presentation) => Some(Current {
                space,
                presentation,
                revealed: false,
                watch: Stopwatch::started(Instant::now(), *self.present.peek()),
            }),
            Err(error) => {
                self.card_failed("card.present", Subject::Card(unit.card), &error);
                None
            }
        }
    }

    fn show(mut self, current: Option<Current>, remaining: usize, next_step_at: Option<OffsetDateTime>) {
        if let Some(session) = self.session.write().as_mut() {
            session.current = current;
            session.remaining = remaining;
            session.next_step_at = next_step_at;
            session.turn += 1;
        }
        self.show_card();
    }

    pub(super) fn show_card(self) {
        let session = self.session.peek();
        let Some(session) = session.as_ref() else {
            return;
        };
        let Some(current) = session.current.as_ref() else {
            self.shown.read().set(None);
            self.send(HostMessage::HideCard);
            return;
        };
        let prompt = current.presentation.prompt();
        self.shown.read().set(Some(Shown::Card(current.space)));
        self.send(HostMessage::ShowCard {
            question: prompt.question.clone(),
            answer: current.revealed.then(|| prompt.answer.clone()),
        });
    }

    pub(super) fn reveal(mut self) {
        if let Some(session) = self.session.write().as_mut()
            && let Some(current) = session.current.as_mut()
        {
            if current.revealed {
                return;
            }
            current.revealed = true;
        }
        self.show_card();
    }

    pub(super) fn rate(self, rating: Rating) {
        let current = self.session.peek().as_ref().and_then(|session| session.current.clone());
        let Some(current) = current.filter(|current| current.revealed) else {
            return;
        };
        let unit = current.presentation.unit();
        let took = current.watch.elapsed(Instant::now());
        self.dismiss();
        match self.services().cards().answer(&current.presentation, rating, took) {
            Ok(_) => self.next_card(),
            Err(error) => {
                self.card_failed("card.answer", Subject::Card(unit.card), &error);
                if matches!(error, CardError::PresentationExpired | CardError::Conflict) {
                    self.next_card();
                }
            }
        }
    }

    pub(super) fn undo_review(self) {
        let Some(scope) = self.session.peek().as_ref().map(|session| session.scope) else {
            return;
        };
        match self.services().cards().undo(scope) {
            Ok(entry) => {
                self.inform("Última resposta desfeita.");
                let cards = self.services();
                let queue = cards.cards().queue(scope).unwrap_or_default();
                let current = self.present(entry.space, entry.unit);
                let remaining = queue.items.len();
                self.show(current, remaining, queue.next_step_at);
            }
            Err(error) => self.card_failed("card.undo", Subject::App, &error),
        }
    }

    pub(super) fn card_key(self, key: &str) {
        let revealed = {
            let session = self.session.peek();
            let Some(session) = session.as_ref() else {
                return;
            };
            session.current.as_ref().map(|current| current.revealed)
        };
        match (key, revealed) {
            ("u", _) => self.undo_review(),
            (" " | "Enter", Some(false)) => self.reveal(),
            (" " | "Enter", Some(true)) => self.rate(Rating::Good),
            ("1", _) => self.rate(Rating::Again),
            ("2", _) => self.rate(Rating::Hard),
            ("3", _) => self.rate(Rating::Good),
            ("4", _) => self.rate(Rating::Easy),
            _ => {}
        }
    }

    pub(super) fn presence(mut self, active: bool) {
        self.present.set(active);
        if let Some(session) = self.session.write().as_mut()
            && let Some(current) = session.current.as_mut()
        {
            current.watch.set_running(Instant::now(), active);
        }
    }

    pub(super) fn tick_session(self) {
        let due = {
            let session = self.session.peek();
            session
                .as_ref()
                .filter(|session| session.current.is_none())
                .and_then(|session| session.next_step_at)
                .is_some_and(|at| at <= self.services().clock.now_utc())
        };
        if due {
            self.next_card();
        }
    }

    pub(super) fn card_is_shown(&self) -> bool {
        let session = (self.session)();
        session.is_some_and(|session| session.current.is_some())
    }

    fn space_name(&self, id: SpaceId) -> String {
        let found = self.services().spaces.find(id).ok().flatten();
        found.map(|space| space.name.as_str().to_owned()).unwrap_or_default()
    }
}

#[component]
pub fn SessionHead() -> Element {
    let ctl = use_context::<Ctl>();
    let Some(session) = (ctl.session)() else {
        return rsx! {};
    };
    let title = match (session.scope, &session.current) {
        (Scope::Study(space), _) => ctl.space_name(space),
        (Scope::AllStudies, Some(current)) => ctl.space_name(current.space),
        (Scope::AllStudies, None) => "Todos os estudos".to_owned(),
    };
    let remaining = session.remaining;
    let waiting = session.next_step_at.map(|at| {
        let seconds = (at - ctl.services().clock.now_utc()).whole_seconds().max(1);
        minutes_text(u32::try_from(seconds).unwrap_or(u32::MAX).div_ceil(60))
    });
    rsx! {
        header { class: "review-head",
            div { class: "row",
                button { class: "link", onclick: move |_| ctl.leave_session(), "← Sair da revisão" }
                h1 { class: "grow", "{title}" }
                if session.current.is_some() {
                    span { class: "muted", id: "progress",
                        if remaining == 1 { "Falta 1" } else { "Faltam {remaining}" }
                    }
                }
                button { id: "undo", title: "U", onclick: move |_| ctl.undo_review(), "Desfazer" }
            }
            p { class: "muted",
                kbd { "Espaço" }
                " mostrar · "
                kbd { "1" }
                " a "
                kbd { "4" }
                " avaliar · "
                kbd { "U" }
                " desfazer · "
                kbd { "Esc" }
                " sair"
            }
            if session.current.is_none() {
                div { key: "{session.turn}",
                    if let Some(wait) = waiting {
                        p { id: "session-waiting", role: "status",
                            "Nada para agora. Um card em passo de aprendizado volta em {wait}."
                        }
                    } else {
                        p { id: "session-done", role: "status", "Nada mais para revisar." }
                    }
                    button { class: "primary", onmounted: focus, onclick: move |_| ctl.leave_session(), "Voltar" }
                }
            }
        }
    }
}

#[component]
pub fn SessionFoot() -> Element {
    let ctl = use_context::<Ctl>();
    let Some(session) = (ctl.session)() else {
        return rsx! {};
    };
    let Some(current) = session.current else {
        return rsx! {};
    };
    let intervals = current.presentation.intervals();
    let ratings = [
        (Rating::Again, "rate-again", "1", "Errei"),
        (Rating::Hard, "rate-hard", "2", "Difícil"),
        (Rating::Good, "rate-good", "3", "Bom"),
        (Rating::Easy, "rate-easy", "4", "Fácil"),
    ];
    rsx! {
        footer { class: "review-foot",
            if current.revealed {
                for (rating, id, key, name) in ratings {
                    button {
                        key: "{session.turn}-{id}",
                        id,
                        class: if rating == Rating::Good { "rating primary" } else { "rating" },
                        title: key,
                        onmounted: move |event| {
                            if rating == Rating::Good {
                                focus(event);
                            }
                        },
                        onclick: move |_| ctl.rate(rating),
                        span { "{name}" }
                        span { class: "interval", {interval_text(intervals.get(rating))} }
                    }
                }
            } else {
                button {
                    key: "{session.turn}-reveal",
                    id: "reveal",
                    class: "primary",
                    onmounted: focus,
                    onclick: move |_| ctl.reveal(),
                    "Mostrar resposta"
                }
            }
        }
    }
}

#[component]
pub fn ReviewHome() -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let services = ctl.services();
    let mut studies = services.spaces().list().unwrap_or_default();
    studies.retain(|space| space.kind == SpaceKind::Study && !space.archived);
    studies.sort_by(|one, other| one.name.key().cmp(other.name.key()));
    let cards = services.cards();
    let due: Vec<(SpaceId, String, usize)> = studies
        .into_iter()
        .map(|space| {
            let waiting = cards.queue(Scope::Study(space.id)).map_or(0, |queue| queue.items.len());
            (space.id, space.name.as_str().to_owned(), waiting)
        })
        .collect();
    let total: usize = due.iter().map(|(_, _, waiting)| waiting).sum();
    rsx! {
        div { class: "page",
            h1 { "Revisão" }
            if due.is_empty() {
                p { class: "muted", "Nenhum estudo ainda. Crie um estudo e seus cards para revisar." }
            } else {
                div { class: "row",
                    button {
                        class: "primary",
                        disabled: total == 0,
                        onmounted: focus,
                        onclick: move |_| ctl.request(Action::Go(Screen::Session(Scope::AllStudies))),
                        "Revisar todos os estudos ({total})"
                    }
                }
            }
            ul { class: "list", id: "due",
                for (id, name, waiting) in due {
                    li { key: "{id}",
                        button { class: "title", onclick: move |_| ctl.request(Action::Go(Screen::Cards(id))), "{name}" }
                        span { class: "muted", "{waiting} para hoje" }
                        button {
                            aria_label: "Revisar {name}",
                            disabled: waiting == 0,
                            onclick: move |_| ctl.request(Action::Go(Screen::Session(Scope::Study(id)))),
                            "Revisar"
                        }
                    }
                }
            }
        }
    }
}
