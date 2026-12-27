use std::time::Duration;

use cards::{AdviceOutcome, Level, ModelId, Retention, RetentionAdvice, StudyOptions, TuningError};
use dioxus::prelude::*;
use kernel::SpaceId;

use super::background::off;
use super::controller::focus;
use super::{Action, Ctl, Screen};
use crate::journal::Subject;
use crate::memory;
use crate::wording::card_message;

const POLL: Duration = Duration::from_millis(500);

#[derive(Clone, PartialEq)]
struct Version {
    id: ModelId,
    label: String,
    current: bool,
}

#[derive(Clone, PartialEq, Default)]
struct View {
    name: String,
    current: String,
    automatic: bool,
    missing: u32,
    retention: f64,
    evaluations: Vec<String>,
    versions: Vec<Version>,
}

#[derive(Clone, PartialEq)]
enum Estimate {
    Idle,
    Working,
    NotEnough(u32),
    Ready(RetentionAdvice),
}

fn message(error: &TuningError) -> String {
    match error {
        TuningError::Cards(error) => card_message(error),
        _ => "Não foi possível acessar o modelo de memória.".to_owned(),
    }
}

fn failed(ctl: Ctl, operation: &'static str, space: SpaceId, error: &TuningError) {
    ctl.services()
        .journal
        .record(operation, Subject::Space(space), "failed");
    ctl.warn(message(error));
}

fn load(ctl: Ctl, space: SpaceId) -> Result<View, TuningError> {
    let services = ctl.services();
    let tuning = services.tuning.tuning();
    let found = services.spaces.find(space).ok().flatten();
    let local = |at| time::OffsetDateTime::to_offset(at, services.clock.local_offset(at));
    let active = tuning.active(space)?;
    let activations = tuning.activations(space)?;
    let since = activations.last().map(|one| (one.cause, local(one.at)));
    let level_of = |id: &ModelId| {
        let found = activations.iter().find(|one| one.version.model.id == *id);
        found.map(|one| one.version.level)
    };
    let evaluations = tuning.evaluations(space)?.into_iter().rev().map(|mut one| {
        one.at = local(one.at);
        memory::evaluation(&one, one.activated.as_ref().and_then(level_of))
    });
    let versions = tuning.versions(space)?.into_iter().map(|version| {
        let first = activations.iter().find(|one| one.version.model.id == version.model.id);
        let label = match first {
            Some(one) if version.level != Level::Default => {
                format!(
                    "{} de {}",
                    memory::level_name(version.level),
                    memory::date(local(one.at))
                )
            }
            _ => memory::level_name(version.level).to_owned(),
        };
        Version {
            current: version.model.id == active.model.id,
            id: version.model.id,
            label,
        }
    });
    Ok(View {
        name: found.map(|space| space.name.as_str().to_owned()).unwrap_or_default(),
        current: memory::in_use(active.level, since),
        automatic: tuning.automatic(space)?,
        missing: tuning.missing(space)?,
        retention: services.cards().options(space)?.retention.value(),
        evaluations: evaluations.collect(),
        versions: versions.collect(),
    })
}

impl Ctl {
    pub(super) fn cancel_retention_choice(mut self) -> bool {
        self.retention_choice.write().take().is_some()
    }
}

#[component]
pub fn MemoryModel(id: ReadSignal<SpaceId>) -> Element {
    let ctl = use_context::<Ctl>();
    let id = id();
    let view = use_memo(move || {
        ctl.watch_data();
        load(ctl, id).map_err(|error| message(&error))
    });
    // An evaluation may end while the screen is open.
    use_future(move || async move {
        let mut busy = ctl.services().tuning.busy();
        loop {
            tokio::time::sleep(POLL).await;
            let now = ctl.services().tuning.busy();
            if now != busy {
                busy = now;
                ctl.changed();
            }
        }
    });
    let view = match view() {
        Ok(view) => view,
        Err(reason) => return rsx! { div { class: "page", role: "alert", p { "{reason}" } } },
    };
    rsx! {
        div { class: "page",
            button { class: "link", onmounted: focus, onclick: move |_| ctl.request(Action::Go(Screen::Space(id))),
                "← {view.name}" }
            h1 { "Modelo de memória de {view.name}" }
            p { class: "muted", "O modelo prevê quando cada card seria esquecido. Trocar de modelo não muda as datas já marcadas." }
            h2 { "Em uso" }
            p { id: "model-current", "{view.current}" }
            label {
                input {
                    id: "model-automatic",
                    r#type: "checkbox",
                    checked: view.automatic,
                    onchange: move |event| {
                        let outcome = ctl.services().tuning.tuning().set_automatic(id, event.checked());
                        if let Err(error) = outcome {
                            failed(ctl, "model.automatic", id, &error);
                        }
                        ctl.changed();
                    },
                }
                " Ajustar sozinho, no máximo uma avaliação a cada 30 dias"
            }
            p { id: "model-missing", {memory::missing(view.missing)} }
            h2 { "Avaliações" }
            if view.evaluations.is_empty() {
                p { id: "model-evaluations", class: "muted", "Nenhuma avaliação até agora." }
            } else {
                ul { id: "model-evaluations",
                    for (index, text) in view.evaluations.iter().enumerate() {
                        li { key: "{index}", "{text}" }
                    }
                }
            }
            Versions { space: id, versions: view.versions.clone() }
            RetentionSection { space: id, current: view.retention }
        }
    }
}

#[component]
fn Versions(space: SpaceId, versions: Vec<Version>) -> Element {
    let ctl = use_context::<Ctl>();
    let mut working = use_signal(|| false);
    let restore = move |version: ModelId| {
        let center = ctl.services().tuning.clone();
        working.set(true);
        spawn(async move {
            let done = off(move || center.restore(space, &version)).await;
            working.set(false);
            match done.flatten() {
                Some(Ok(())) => ctl.inform("Versão reativada. Ela vale a partir da próxima resposta de cada card."),
                Some(Err(error)) => failed(ctl, "model.restore", space, &error),
                None => ctl.warn("O modelo está sendo avaliado agora; tente de novo em instantes."),
            }
            ctl.changed();
        });
    };
    rsx! {
        h2 { "Versões" }
        p { class: "muted", "Com o ajuste ligado, uma avaliação futura pode trocar de modelo outra vez." }
        ul { id: "model-versions",
            for version in versions {
                li { key: "{version.id.as_str()}",
                    span { "{version.label}" }
                    if version.current {
                        strong { " (em uso)" }
                    } else {
                        " "
                        button {
                            aria_label: "Voltar a esta versão: {version.label}",
                            disabled: working(),
                            onclick: {
                                let id = version.id.clone();
                                let mut restore = restore;
                                move |_| restore(id.clone())
                            },
                            "Voltar a esta versão"
                        }
                    }
                }
            }
        }
    }
}

fn apply(mut ctl: Ctl, space: SpaceId, value: f64) {
    ctl.retention_choice.set(None);
    let services = ctl.services();
    let cards = services.cards();
    let saved = cards.options(space).and_then(|options| {
        let retention = Retention::new(value)?;
        cards.set_options(space, StudyOptions { retention, ..options })
    });
    match saved {
        Ok(()) => ctl.inform(format!("Retenção desejada alterada para {}.", memory::percent(value))),
        Err(error) => ctl.warn(card_message(&error)),
    }
    ctl.changed();
}

#[component]
fn RetentionSection(space: SpaceId, current: f64) -> Element {
    let mut ctl = use_context::<Ctl>();
    let mut estimate = use_signal(|| Estimate::Idle);
    let calculate = move |_| {
        let center = ctl.services().tuning.clone();
        estimate.set(Estimate::Working);
        spawn(async move {
            let done = off(move || center.tuning().suggest_retention(space)).await;
            match done {
                Some(Ok(AdviceOutcome::Ready(advice))) => estimate.set(Estimate::Ready(advice)),
                Some(Ok(AdviceOutcome::NotEnough { missing })) => estimate.set(Estimate::NotEnough(missing)),
                Some(Err(error)) => {
                    estimate.set(Estimate::Idle);
                    failed(ctl, "model.retention", space, &error);
                }
                None => estimate.set(Estimate::Idle),
            }
        });
    };
    let now = memory::percent(current);
    let chosen = (ctl.retention_choice)();
    rsx! {
        h2 { "Retenção desejada" }
        p { id: "retention-current", "Hoje: {now}. É a chance de lembrar um card no dia em que ele volta; pedir mais custa mais revisões." }
        button { id: "retention-estimate", disabled: estimate() == Estimate::Working, onclick: calculate, "Estimar a carga" }
        match estimate() {
            Estimate::Idle => rsx! {},
            Estimate::Working => rsx! { p { role: "status", "Calculando…" } },
            Estimate::NotEnough(missing) => rsx! {
                p { id: "retention-missing", role: "status",
                    "Faltam {missing} respostas neste estudo para estimar a carga." }
            },
            Estimate::Ready(advice) => rsx! {
                p { class: "muted", "Médias estimadas para os próximos {advice.days} dias, com o seu ritmo de respostas." }
                table { id: "retention-options",
                    thead {
                        tr {
                            th { scope: "col", "Retenção" }
                            th { scope: "col", "Tempo por dia" }
                            th { scope: "col", "Revisões por dia" }
                            th { scope: "col", "Escolha" }
                        }
                    }
                    tbody {
                        for option in advice.options.clone() {
                            tr { key: "{option.retention.value()}",
                                th { scope: "row", {memory::percent(option.retention.value())} }
                                td { {memory::minutes(option.seconds_per_day)} }
                                td { {memory::reviews_per_day(option.reviews_per_day)} }
                                td {
                                    if option.retention.value() == current {
                                        "em uso"
                                    } else {
                                        button {
                                            aria_label: "Usar {memory::percent(option.retention.value())}",
                                            onclick: move |_| ctl.retention_choice.set(Some(option.retention.value())),
                                            "Usar"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            },
        }
        if let Some(value) = chosen {
            div { class: "alert info", role: "alertdialog", id: "retention-confirm", aria_labelledby: "retention-question",
                p { id: "retention-question",
                    "Mudar a retenção desejada de {now} para {memory::percent(value)}? As datas já marcadas não mudam." }
                div { class: "row",
                    button { class: "primary", onclick: move |_| apply(ctl, space, value),
                        "Mudar para {memory::percent(value)}" }
                    button { onmounted: focus, onclick: move |_| ctl.retention_choice.set(None), "Manter {now}" }
                }
            }
        }
    }
}
