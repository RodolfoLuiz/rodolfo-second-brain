use cards::{CardContent, CardDraft, Shelf, Target};
use dioxus::prelude::*;
use kernel::{DraftId, SpaceId};

use super::cards::{CardFields, DiscardChanges, Fields, summary};
use super::controller::focus;
use super::origin::{OriginLine, origin};
use super::{Action, Ctl, Screen};
use crate::journal::{Subject, card_code};
use crate::wording::card_message;

#[derive(Clone, PartialEq)]
struct Editing {
    id: DraftId,
    revision: u64,
    original: Fields,
    fields: Fields,
}

#[derive(Clone, PartialEq, Default)]
pub struct DraftForm {
    space: Option<SpaceId>,
    editing: Option<Editing>,
    leaving: bool,
    generation: u64,
    wants_focus: bool,
}

impl DraftForm {
    fn refocus(&mut self) {
        self.generation += 1;
        self.wants_focus = true;
    }
}

impl Ctl {
    pub(super) fn open_drafts(mut self, space: SpaceId) {
        let mut form = self.draft_form.write();
        if form.space != Some(space) {
            *form = DraftForm {
                space: Some(space),
                ..DraftForm::default()
            };
        }
        form.leaving = false;
        form.refocus();
    }

    pub(super) fn cancel_draft_step(mut self) -> bool {
        let mut form = self.draft_form.write();
        let leaving = form.leaving;
        let Some(editing) = &form.editing else {
            return false;
        };
        if !leaving && editing.fields != editing.original {
            form.leaving = true;
        } else {
            if !leaving {
                form.editing = None;
            }
            form.leaving = false;
            form.refocus();
        }
        true
    }

    fn drop_draft_edit(mut self) {
        let mut form = self.draft_form.write();
        form.editing = None;
        form.leaving = false;
        form.refocus();
    }

    fn draft_failed(self, operation: &'static str, space: SpaceId, error: &cards::CardError) {
        self.services()
            .journal
            .record(operation, Subject::Space(space), card_code(error));
        self.warn(card_message(error));
    }

    fn decided(mut self) {
        self.dismiss();
        self.draft_form.write().refocus();
        self.changed();
    }

    fn approve_draft(self, space: SpaceId, id: DraftId, revision: u64) {
        match self.services().assistant.drafting().approve(space, id, revision) {
            Ok(_) => self.decided(),
            Err(error) => self.draft_failed("draft.approve", space, &error),
        }
    }

    fn discard_draft(self, space: SpaceId, id: DraftId, revision: u64) {
        match self.services().assistant.drafting().discard(space, id, revision) {
            Ok(()) => self.decided(),
            Err(error) => self.draft_failed("draft.discard", space, &error),
        }
    }

    fn approve_edited(mut self, space: SpaceId) {
        let Some(editing) = self.draft_form.peek().editing.clone() else {
            return;
        };
        let mut revision = editing.revision;
        if editing.fields != editing.original {
            let content = editing.fields.content();
            let services = self.services();
            match services.assistant.drafting().edit(space, editing.id, revision, content) {
                Ok(draft) => revision = draft.revision(),
                Err(error) => {
                    self.draft_failed("draft.edit", space, &error);
                    return;
                }
            }
            if let Some(open) = self.draft_form.write().editing.as_mut() {
                open.revision = revision;
                open.original = editing.fields.clone();
            }
        }
        match self
            .services()
            .assistant
            .drafting()
            .approve(space, editing.id, revision)
        {
            Ok(_) => {
                self.draft_form.write().editing = None;
                self.decided();
            }
            Err(error) => self.draft_failed("draft.approve", space, &error),
        }
    }
}

fn sides(content: &CardContent) -> (String, Option<String>) {
    match content {
        CardContent::Basic { front, back } | CardContent::Reversible { front, back } => {
            (front.clone(), Some(back.clone()))
        }
        CardContent::Cloze { text } => (text.clone(), None),
    }
}

fn resembled(shelf: &Shelf, target: Target) -> Option<String> {
    let content = match target {
        Target::Card(id) => shelf.cards.iter().find(|card| card.id == id).map(|card| &card.content),
        Target::Draft(id) => shelf.drafts.iter().find(|one| one.id() == id).map(CardDraft::content),
    };
    content.map(summary)
}

#[component]
pub fn DraftList(id: ReadSignal<SpaceId>) -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let id = id();
    let name = ctl.services().spaces.find(id).ok().flatten();
    let name = name.map(|space| space.name.as_str().to_owned()).unwrap_or_default();
    let services = ctl.services();
    let assistant = &services.assistant;
    let listed = assistant.drafting().list(id);
    let shelf = assistant.drafts.shelf(id).unwrap_or_default();
    let form = (ctl.draft_form)();
    let editing = form.editing.as_ref().map(|editing| editing.id);
    let generation = form.generation;
    let autofocus = move |event: MountedEvent| {
        let mut signal = ctl.draft_form;
        if signal.peek().wants_focus {
            signal.write().wants_focus = false;
            focus(event);
        }
    };
    rsx! {
        div { class: "page",
            button { class: "link", onclick: move |_| ctl.request(Action::Go(Screen::Space(id))), "← {name}" }
            h1 { "Rascunhos de {name}" }
            match listed {
                Err(error) => rsx! { p { class: "problem", role: "alert", {card_message(&error)} } },
                Ok(drafts) => {
                    let pending: Vec<CardDraft> =
                        drafts.into_iter().filter(|draft| draft.state().is_pending()).collect();
                    rsx! {
                        p { id: "draft-count", class: "muted",
                            "Aguardando aprovação: {pending.len()}. Um rascunho só entra na revisão depois de aprovado."
                        }
                        ul { class: "list", id: "draft-list",
                            for (place, draft) in pending.into_iter().enumerate() {
                                {
                                    let (draft_id, revision) = (draft.id(), draft.revision());
                                    let (front, back) = sides(draft.content());
                                    let about = summary(draft.content());
                                    let close: Vec<String> = assistant
                                        .drafting()
                                        .similar_to(id, draft_id)
                                        .unwrap_or_default()
                                        .into_iter()
                                        .filter_map(|similar| resembled(&shelf, similar.target))
                                        .collect();
                                    let found = origin(ctl, id, draft.source(), None);
                                    let fields = Fields::of(draft.content());
                                    rsx! {
                                        li { key: "{draft_id}-{generation}", class: "draft",
                                            if editing == Some(draft_id) {
                                                DraftEditor { space: id }
                                            } else {
                                                p { class: "card-text", "{front}" }
                                                if let Some(back) = back {
                                                    p { class: "card-text muted", "{back}" }
                                                }
                                            }
                                            for other in close {
                                                p { class: "problem", "Muito parecido com: {other}" }
                                            }
                                            OriginLine { space: id, origin: found, about: about.clone() }
                                            if editing != Some(draft_id) {
                                                div { class: "row",
                                                    button {
                                                        class: "primary approve",
                                                        aria_label: "Aprovar: {about}",
                                                        onmounted: move |event| {
                                                            if place == 0 {
                                                                autofocus(event);
                                                            }
                                                        },
                                                        onclick: move |_| ctl.approve_draft(id, draft_id, revision),
                                                        "Aprovar"
                                                    }
                                                    button {
                                                        aria_label: "Editar: {about}",
                                                        onclick: move |_| {
                                                            let mut signal = ctl.draft_form;
                                                            let mut form = signal.write();
                                                            form.editing = Some(Editing {
                                                                id: draft_id,
                                                                revision,
                                                                original: fields.clone(),
                                                                fields: fields.clone(),
                                                            });
                                                            form.leaving = false;
                                                            form.refocus();
                                                        },
                                                        "Editar"
                                                    }
                                                    button {
                                                        class: "danger",
                                                        aria_label: "Descartar: {about}",
                                                        onclick: move |_| ctl.discard_draft(id, draft_id, revision),
                                                        "Descartar"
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
        }
    }
}

#[component]
fn DraftEditor(space: SpaceId) -> Element {
    let ctl = use_context::<Ctl>();
    let mut signal = ctl.draft_form;
    let form = signal();
    let Some(editing) = form.editing.clone() else {
        return rsx! {};
    };
    rsx! {
        form {
            id: "draft-form",
            class: "card-form",
            onsubmit: move |event| {
                event.prevent_default();
                ctl.approve_edited(space);
            },
            onkeydown: move |event| {
                if event.key() == Key::Enter && event.modifiers().ctrl() {
                    event.prevent_default();
                    ctl.approve_edited(space);
                }
            },
            CardFields {
                fields: editing.fields,
                generation: form.generation,
                locked: false,
                onedit: move |edit| {
                    if let Some(open) = signal.write().editing.as_mut() {
                        open.fields.apply(edit);
                    }
                },
                onready: move |event| {
                    if signal.peek().wants_focus {
                        signal.write().wants_focus = false;
                        focus(event);
                    }
                },
            }
            if form.leaving {
                DiscardChanges {
                    onkeep: move |_| {
                        ctl.cancel_draft_step();
                    },
                    ondiscard: move |_| ctl.drop_draft_edit(),
                }
            }
            div { class: "row",
                button { class: "primary", r#type: "submit", "Salvar e aprovar" }
                button {
                    r#type: "button",
                    onclick: move |_| {
                        ctl.cancel_draft_step();
                    },
                    "Cancelar"
                }
                span { class: "muted",
                    kbd { "Ctrl+Enter" }
                    " salva e aprova"
                }
            }
        }
    }
}
