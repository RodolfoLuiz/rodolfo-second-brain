use cards::{Card, CardContent, LearningStep, Retention, Scope, StudyDay, StudyOptions};
use dioxus::prelude::*;
use kernel::{CardId, SpaceId};
use time::Duration;

use super::controller::focus;
use super::origin::{OriginLine, origin};
use super::{Action, Ctl, Screen};
use crate::journal::{Subject, card_code};
use crate::review::{parse_retention, percent};
use crate::wording::card_message;

const SUMMARY: usize = 90;
const LOAD_DAYS: u32 = 14;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Kind {
    #[default]
    Basic,
    Reversible,
    Cloze,
}

#[derive(Clone, PartialEq, Default)]
pub struct Fields {
    kind: Kind,
    front: String,
    back: String,
    text: String,
}

impl Fields {
    pub(super) fn of(content: &CardContent) -> Self {
        match content {
            CardContent::Basic { front, back } => Self {
                kind: Kind::Basic,
                front: front.clone(),
                back: back.clone(),
                ..Self::default()
            },
            CardContent::Reversible { front, back } => Self {
                kind: Kind::Reversible,
                front: front.clone(),
                back: back.clone(),
                ..Self::default()
            },
            CardContent::Cloze { text } => Self {
                kind: Kind::Cloze,
                text: text.clone(),
                ..Self::default()
            },
        }
    }

    pub(super) fn apply(&mut self, edit: Edit) {
        match edit {
            Edit::Kind(kind) => self.kind = kind,
            Edit::Front(text) => self.front = text,
            Edit::Back(text) => self.back = text,
            Edit::Text(text) => self.text = text,
        }
    }

    pub(super) fn content(&self) -> CardContent {
        let (front, back) = (self.front.clone(), self.back.clone());
        match self.kind {
            Kind::Basic => CardContent::Basic { front, back },
            Kind::Reversible => CardContent::Reversible { front, back },
            Kind::Cloze => CardContent::Cloze {
                text: self.text.clone(),
            },
        }
    }
}

#[derive(Clone, PartialEq)]
pub(super) enum Edit {
    Kind(Kind),
    Front(String),
    Back(String),
    Text(String),
}

#[derive(Clone, PartialEq)]
enum Leaving {
    Close,
    Open(CardId, u64, Fields),
}

#[derive(Clone, PartialEq, Default)]
pub struct CardForm {
    space: Option<SpaceId>,
    new: Fields,
    editing: Option<(CardId, u64, Fields)>,
    original: Fields,
    leaving: Option<Leaving>,
    deleting: Option<(CardId, u64)>,
    generation: u64,
    wants_focus: bool,
}

impl CardForm {
    fn fields(&self) -> &Fields {
        self.editing.as_ref().map_or(&self.new, |(_, _, fields)| fields)
    }

    fn fields_mut(&mut self) -> &mut Fields {
        match &mut self.editing {
            Some((_, _, fields)) => fields,
            None => &mut self.new,
        }
    }

    fn dirty(&self) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|(_, _, fields)| *fields != self.original)
    }

    fn edit(&mut self, id: CardId, revision: u64, fields: Fields) {
        if self.dirty() && self.editing.as_ref().is_some_and(|(open, _, _)| *open != id) {
            self.leaving = Some(Leaving::Open(id, revision, fields));
            return;
        }
        if !self.dirty() {
            self.original = fields.clone();
            self.editing = Some((id, revision, fields));
        }
        self.leaving = None;
        self.refocus();
    }

    fn discard_changes(&mut self) {
        match self.leaving.take() {
            Some(Leaving::Open(id, revision, fields)) => {
                self.original = fields.clone();
                self.editing = Some((id, revision, fields));
            }
            Some(Leaving::Close) | None => self.editing = None,
        }
        self.refocus();
    }

    fn refocus(&mut self) {
        self.generation += 1;
        self.wants_focus = true;
    }
}

impl Ctl {
    pub(super) fn open_cards(mut self, space: SpaceId) {
        let mut form = self.card_form.write();
        if form.space != Some(space) {
            *form = CardForm {
                space: Some(space),
                ..CardForm::default()
            };
        }
        form.deleting = None;
        form.refocus();
    }

    pub(super) fn cancel_card_step(mut self) -> bool {
        let mut form = self.card_form.write();
        if form.leaving.take().is_some() || form.deleting.take().is_some() {
            form.refocus();
        } else if form.dirty() {
            form.leaving = Some(Leaving::Close);
        } else if form.editing.take().is_some() {
            form.refocus();
        } else {
            return false;
        }
        true
    }

    fn card_done<T>(self, operation: &'static str, subject: Subject, outcome: Result<T, cards::CardError>) -> bool {
        match outcome {
            Ok(_) => {
                self.dismiss();
                self.changed();
                true
            }
            Err(error) => {
                self.services().journal.record(operation, subject, card_code(&error));
                self.warn(card_message(&error));
                false
            }
        }
    }

    fn save_card(mut self, space: SpaceId) {
        let form = self.card_form.peek().clone();
        let services = self.services();
        let content = form.fields().content();
        let saved = match &form.editing {
            Some((id, revision, _)) => self.card_done(
                "card.edit",
                Subject::Card(*id),
                services.cards().edit(space, *id, *revision, content),
            ),
            None => self.card_done(
                "card.create",
                Subject::Space(space),
                services.cards().create(space, content, None),
            ),
        };
        if saved {
            let mut form = self.card_form.write();
            if form.editing.take().is_none() {
                form.new = Fields {
                    kind: form.new.kind,
                    ..Fields::default()
                };
            }
            form.refocus();
        }
    }

    fn delete_card(mut self, space: SpaceId) {
        let Some((id, revision)) = self.card_form.peek().deleting else {
            return;
        };
        let outcome = self.services().cards().delete(space, id, revision);
        self.card_done("card.delete", Subject::Card(id), outcome);
        let mut form = self.card_form.write();
        form.deleting = None;
        if form.editing.as_ref().is_some_and(|(editing, _, _)| *editing == id) {
            form.editing = None;
        }
        form.refocus();
    }
}

pub(super) fn summary(content: &CardContent) -> String {
    let text = match content {
        CardContent::Basic { front, .. } | CardContent::Reversible { front, .. } => front,
        CardContent::Cloze { text } => text,
    };
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(SUMMARY) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

fn kind_name(content: &CardContent) -> &'static str {
    match content {
        CardContent::Basic { .. } => "básico",
        CardContent::Reversible { .. } => "reversível",
        CardContent::Cloze { .. } => "lacuna",
    }
}

fn study_name(ctl: Ctl, id: SpaceId) -> String {
    let found = ctl.services().spaces.find(id).ok().flatten();
    found.map(|space| space.name.as_str().to_owned()).unwrap_or_default()
}

pub fn due_today(ctl: Ctl, space: SpaceId) -> usize {
    let queue = ctl.services().cards().queue(Scope::Study(space));
    queue.map_or(0, |queue| queue.items.len())
}

#[component]
pub fn CardList(id: ReadSignal<SpaceId>) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let id = id();
    let name = study_name(ctl, id);
    let cards: Vec<Card> = ctl.services().cards().list(id).unwrap_or_default();
    let due = due_today(ctl, id);
    let form = (ctl.card_form)();
    let deleting = form.deleting;
    rsx! {
        div { class: "page",
            button { class: "link", onclick: move |_| ctl.request(Action::Go(Screen::Space(id))), "← {name}" }
            h1 { "Cards de {name}" }
            div { class: "row",
                button {
                    id: "review",
                    disabled: due == 0,
                    onclick: move |_| ctl.request(Action::Go(Screen::Session(Scope::Study(id)))),
                    "Revisar ({due})"
                }
                button { onclick: move |_| ctl.request(Action::Go(Screen::Stats(id))), "Estatísticas" }
            }
            CardEditor { id }
            if cards.is_empty() {
                p { class: "muted", "Nenhum card ainda." }
            }
            ul { class: "list", id: "card-list",
                for card in cards {
                    {
                        let text = summary(&card.content);
                        let (card_id, revision, suspended) = (card.id, card.revision, card.suspended);
                        let content = card.content.clone();
                        let found = card.source.as_ref().map(|source| origin(ctl, id, source, Some(card.created_at)));
                        rsx! {
                            li { key: "{card_id}",
                                span { class: "grow card-text", "{text}" }
                                span { class: "tag", {kind_name(&card.content)} }
                                if suspended {
                                    span { class: "badge", "suspenso" }
                                }
                                if let Some(found) = found {
                                    OriginLine { space: id, origin: found, about: text.clone() }
                                }
                                button {
                                    aria_label: "Editar card: {text}",
                                    onclick: move |_| {
                                        let mut signal = ctl.card_form;
                                        let mut form = signal.write();
                                        form.deleting = None;
                                        form.edit(card_id, revision, Fields::of(&content));
                                    },
                                    "Editar"
                                }
                                button {
                                    aria_label: if suspended { "Reativar card: {text}" } else { "Suspender card: {text}" },
                                    onclick: move |_| {
                                        let outcome = ctl.services().cards().set_suspended(id, card_id, revision, !suspended);
                                        ctl.card_done("card.suspend", Subject::Card(card_id), outcome);
                                    },
                                    if suspended { "Reativar" } else { "Suspender" }
                                }
                                button {
                                    class: "danger",
                                    aria_label: "Excluir card: {text}",
                                    onclick: move |_| {
                                        let mut signal = ctl.card_form;
                                        signal.write().deleting = Some((card_id, revision));
                                    },
                                    "Excluir"
                                }
                                if deleting.is_some_and(|(one, _)| one == card_id) {
                                    div { class: "alert confirm", role: "alert",
                                        p { "Excluir este card? O histórico de revisões continua guardado." }
                                        div { class: "row",
                                            button {
                                                id: "confirm-delete",
                                                class: "danger",
                                                onmounted: focus,
                                                onclick: move |_| ctl.delete_card(id),
                                                "Excluir card"
                                            }
                                            button { onclick: move |_| { ctl.cancel_card_step(); }, "Cancelar" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn CardEditor(id: SpaceId) -> Element {
    let ctl = use_context::<Ctl>();
    let mut signal = ctl.card_form;
    let form = signal();
    let fields = form.fields().clone();
    let editing = form.editing.is_some();
    let generation = form.generation;
    let autofocus = move |event: MountedEvent| {
        if signal.peek().wants_focus {
            signal.write().wants_focus = false;
            focus(event);
        }
    };
    rsx! {
        form {
            id: "card-form",
            class: "card-form",
            onsubmit: move |event| {
                event.prevent_default();
                ctl.save_card(id);
            },
            onkeydown: move |event| {
                if event.key() == Key::Enter && event.modifiers().ctrl() {
                    event.prevent_default();
                    ctl.save_card(id);
                }
            },
            h2 { if editing { "Editar card" } else { "Novo card" } }
            CardFields {
                fields,
                generation,
                locked: editing,
                onedit: move |edit| signal.write().fields_mut().apply(edit),
                onready: autofocus,
            }
            if form.leaving.is_some() {
                DiscardChanges {
                    onkeep: move |_| {
                        ctl.cancel_card_step();
                    },
                    ondiscard: move |_| signal.write().discard_changes(),
                }
            }
            div { class: "row",
                button { class: "primary", r#type: "submit", if editing { "Salvar card" } else { "Criar card" } }
                if editing {
                    button { r#type: "button", onclick: move |_| { ctl.cancel_card_step(); }, "Cancelar" }
                }
                span { class: "muted",
                    kbd { "Ctrl+Enter" }
                    " salva"
                }
            }
        }
    }
}

#[component]
pub(super) fn DiscardChanges(onkeep: EventHandler<()>, ondiscard: EventHandler<()>) -> Element {
    rsx! {
        div { id: "discard-changes", class: "alert confirm", role: "alert",
            p { "Descartar as alterações que não foram salvas?" }
            div { class: "row",
                button {
                    id: "keep-editing",
                    r#type: "button",
                    onmounted: focus,
                    onclick: move |_| onkeep.call(()),
                    "Continuar editando"
                }
                button {
                    id: "discard-edit",
                    r#type: "button",
                    class: "danger",
                    onclick: move |_| ondiscard.call(()),
                    "Descartar"
                }
            }
        }
    }
}

#[component]
pub(super) fn CardFields(
    fields: Fields,
    generation: u64,
    locked: bool,
    onedit: EventHandler<Edit>,
    onready: EventHandler<MountedEvent>,
) -> Element {
    rsx! {
        div { class: "row",
            select {
                id: "card-kind",
                aria_label: "Tipo do card",
                disabled: locked,
                onchange: move |event| {
                    onedit.call(Edit::Kind(match event.value().as_str() {
                        "reversible" => Kind::Reversible,
                        "cloze" => Kind::Cloze,
                        _ => Kind::Basic,
                    }));
                },
                option { value: "basic", selected: fields.kind == Kind::Basic, "Básico" }
                option { value: "reversible", selected: fields.kind == Kind::Reversible, "Reversível" }
                option { value: "cloze", selected: fields.kind == Kind::Cloze, "Lacuna" }
            }
            span { class: "muted", "Aceita Markdown e fórmulas, como nas notas." }
        }
        if fields.kind == Kind::Cloze {
            textarea {
                key: "text-{generation}",
                id: "card-text",
                rows: 3,
                aria_label: "Texto com lacunas",
                placeholder: "Texto com lacunas, como {{{{c1::resposta}}}} ou {{{{c1::resposta::dica}}}}",
                initial_value: "{fields.text}",
                onmounted: move |event| onready.call(event),
                oninput: move |event| onedit.call(Edit::Text(event.value())),
            }
        } else {
            div { key: "sides-{generation}",
                textarea {
                    id: "card-front",
                    rows: 2,
                    aria_label: "Frente",
                    placeholder: "Frente",
                    initial_value: "{fields.front}",
                    onmounted: move |event| onready.call(event),
                    oninput: move |event| onedit.call(Edit::Front(event.value())),
                }
                textarea {
                    id: "card-back",
                    rows: 2,
                    aria_label: "Verso",
                    placeholder: "Verso",
                    initial_value: "{fields.back}",
                    oninput: move |event| onedit.call(Edit::Back(event.value())),
                }
            }
        }
    }
}

fn percent_text(value: f64) -> String {
    let tenths = (value * 1000.0).round() / 10.0;
    format!("{tenths}").replace('.', ",")
}

fn day_name(day: StudyDay, today: StudyDay) -> String {
    if day == today {
        "Hoje".to_owned()
    } else if day == today.plus(1) {
        "Amanhã".to_owned()
    } else {
        let date = day.date();
        format!("{:02}/{:02}", date.day(), u8::from(date.month()))
    }
}

fn save_options(ctl: Ctl, id: SpaceId, retention: &str, new_per_day: &str, step: &str) {
    let Some(retention) = parse_retention(retention) else {
        ctl.warn("Informe a retenção como um número, por exemplo 90.");
        return;
    };
    let (Ok(new_per_day), Ok(minutes)) = (new_per_day.trim().parse::<u32>(), step.trim().parse::<u32>()) else {
        ctl.warn("Informe os cards novos por dia e o passo em números inteiros.");
        return;
    };
    let options = Retention::new(retention).and_then(|retention| {
        Ok(StudyOptions {
            retention,
            new_per_day,
            step: LearningStep::new(Duration::minutes(minutes.into()))?,
        })
    });
    let outcome = options.and_then(|options| ctl.services().cards().set_options(id, options));
    if ctl.card_done("card.options", Subject::Space(id), outcome) {
        ctl.inform("Opções de revisão salvas.");
    }
}

#[component]
pub fn Statistics(id: ReadSignal<SpaceId>) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let id = id();
    let name = study_name(ctl, id);
    let services = ctl.services();
    let options = use_hook(|| services.cards().options(id).unwrap_or_default());
    let mut retention = use_signal(|| percent_text(options.retention.value()));
    let mut new_per_day = use_signal(|| options.new_per_day.to_string());
    let mut step = use_signal(|| (options.step.seconds() / 60).to_string());
    let stats = match services.cards().stats(id, LOAD_DAYS) {
        Ok(stats) => stats,
        Err(error) => {
            services
                .journal
                .record("card.stats", Subject::Space(id), card_code(&error));
            return rsx! { div { class: "page", role: "alert", p { {card_message(&error)} } } };
        }
    };
    let observed = match stats.observed {
        Some(observed) => format!(
            "{}% ({} de {} revisões)",
            percent(observed.recalled, observed.total),
            observed.recalled,
            observed.total
        ),
        None => "ainda sem revisões de cards agendados em dias".to_owned(),
    };
    let desired = percent_text(stats.desired.value());
    let highest = stats.load.iter().map(|(_, count)| *count).max().unwrap_or(0).max(1);
    let today = stats.load.first().map(|(day, _)| *day);
    rsx! {
        div { class: "page",
            button { class: "link", onclick: move |_| ctl.request(Action::Go(Screen::Space(id))), "← {name}" }
            h1 { "Estatísticas de {name}" }
            dl {
                dt { "Retenção observada" }
                dd { id: "observed", "{observed}" }
                dt { "Retenção desejada" }
                dd { id: "desired", "{desired}%" }
            }
            h2 { "Carga prevista" }
            p { class: "muted", "Cards já agendados para cada dia; os novos não entram." }
            ul { id: "load", class: "load",
                for (day, count) in stats.load.clone() {
                    li { key: "{day.julian()}",
                        span { class: "day", {day_name(day, today.unwrap_or(day))} }
                        span { class: "bar", style: "width: {count * 240 / highest}px" }
                        span { "{count}" }
                    }
                }
            }
            h2 { "Opções de revisão" }
            form {
                class: "options",
                onsubmit: move |event| {
                    event.prevent_default();
                    save_options(ctl, id, &retention.peek(), &new_per_day.peek(), &step.peek());
                },
                label { r#for: "retention", "Retenção desejada (%)" }
                input {
                    id: "retention",
                    inputmode: "decimal",
                    initial_value: "{retention}",
                    onmounted: focus,
                    oninput: move |event| retention.set(event.value()),
                }
                label { r#for: "new-per-day", "Cards novos por dia" }
                input {
                    id: "new-per-day",
                    inputmode: "numeric",
                    initial_value: "{new_per_day}",
                    oninput: move |event| new_per_day.set(event.value()),
                }
                label { r#for: "step-minutes", "Passo ao errar (minutos)" }
                input {
                    id: "step-minutes",
                    inputmode: "numeric",
                    initial_value: "{step}",
                    oninput: move |event| step.set(event.value()),
                }
                button { r#type: "submit", "Salvar opções" }
            }
        }
    }
}
