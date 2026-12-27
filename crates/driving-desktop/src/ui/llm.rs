use std::time::Duration;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use sync::{DEFAULT_PROVIDER, Effort, ProviderId, ProviderStatus, TaskConfig, TaskKind};

use super::Ctl;
use super::background::off;
use crate::journal::Subject;

pub fn provider_name(id: &ProviderId) -> String {
    match id.0.as_str() {
        DEFAULT_PROVIDER => "Claude Code".to_owned(),
        other => other.to_owned(),
    }
}

impl Ctl {
    pub(super) fn check_provider(mut self) {
        let assistant = self.services().assistant.clone();
        self.provider.set(None);
        spawn_forever(async move {
            let status = off(move || assistant.check()).await;
            self.provider.set(status.or(Some(ProviderStatus::Unknown)));
        });
    }

    pub(super) fn provider_ready(&self) -> bool {
        matches!((self.provider)(), Some(ProviderStatus::Ready { .. }))
    }
}

#[component]
pub fn ProviderLine() -> Element {
    let ctl = use_context::<Ctl>();
    let status = (ctl.provider)();
    let (class, text) = match &status {
        None => ("muted", "Verificando o Claude Code…".to_owned()),
        Some(ProviderStatus::Ready { version }) => ("", format!("O Claude Code está pronto (versão {version}).")),
        Some(other) => ("problem", other.guidance().to_owned()),
    };
    rsx! {
        div { class: "row",
            p { id: "provider", class: "grow {class}", role: "status", "{text}" }
            button { disabled: status.is_none(), onclick: move |_| ctl.check_provider(), "Verificar de novo" }
        }
    }
}

#[component]
pub fn LlmSection() -> Element {
    let ctl = use_context::<Ctl>();
    use_hook(|| ctl.check_provider());
    rsx! {
        section { id: "llm",
            h2 { "Provedor de LLM" }
            ProviderLine {}
            TaskForm { task: TaskKind::CardGeneration, id: "cards", title: "Geração de cards" }
            TaskForm { task: TaskKind::ConceptExtraction, id: "concepts", title: "Extração de conceitos" }
        }
    }
}

fn save(ctl: Ctl, task: TaskKind, provider: &str, model: &str, effort: &str, seconds: &str) {
    let Ok(seconds) = seconds.trim().parse::<u64>() else {
        ctl.warn("Informe o tempo limite em segundos.");
        return;
    };
    let config = TaskConfig {
        provider: ProviderId(provider.to_owned()),
        model: model.trim().to_owned(),
        effort: match effort {
            "low" => Effort::Low,
            "high" => Effort::High,
            _ => Effort::Medium,
        },
        timeout: Duration::from_secs(seconds),
    };
    match ctl.services().assistant.config().set(task, config) {
        Ok(()) => ctl.inform("Configuração do provedor salva."),
        Err(error) => {
            ctl.services().journal.record("llm.configure", Subject::App, "invalid");
            ctl.warn(crate::wording::sentence(&error.to_string()));
        }
    }
}

#[component]
fn TaskForm(task: ReadSignal<TaskKind>, id: &'static str, title: &'static str) -> Element {
    let ctl = use_context::<Ctl>();
    let task = task();
    let stored = use_hook(|| {
        let found = ctl.services().assistant.config().get(task);
        found.map_err(|error| crate::wording::sentence(&error.to_string()))
    });
    let current = stored.clone().unwrap_or_default();
    let mut provider = use_signal(|| current.provider.0.clone());
    let mut model = use_signal(|| current.model.clone());
    let mut effort = use_signal(|| {
        match current.effort {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
        }
        .to_owned()
    });
    let mut seconds = use_signal(|| current.timeout.as_secs().to_string());
    let unknown = current.provider.0 != DEFAULT_PROVIDER;
    rsx! {
        form {
            id: "llm-{id}",
            class: "options",
            onsubmit: move |event| {
                event.prevent_default();
                save(ctl, task, &provider.peek(), &model.peek(), &effort.peek(), &seconds.peek());
            },
            h3 { "{title}" }
            if let Err(error) = stored {
                p { class: "problem", role: "alert", "{error} Salvar substitui a configuração gravada." }
            }
            if unknown {
                p { class: "problem", role: "alert",
                    "O provedor configurado é desconhecido: {current.provider.0}. A tarefa não roda com outro."
                }
            }
            label { r#for: "{id}-provider", "Provedor" }
            select {
                id: "{id}-provider",
                onchange: move |event| provider.set(event.value()),
                option { value: DEFAULT_PROVIDER, selected: !unknown, "Claude Code" }
                if unknown {
                    option { value: "{current.provider.0}", selected: true, "{current.provider.0}" }
                }
            }
            label { r#for: "{id}-model", "Modelo" }
            input { id: "{id}-model", initial_value: "{model}", oninput: move |event| model.set(event.value()) }
            label { r#for: "{id}-effort", "Esforço" }
            select {
                id: "{id}-effort",
                onchange: move |event| effort.set(event.value()),
                option { value: "low", selected: current.effort == Effort::Low, "Baixo" }
                option { value: "medium", selected: current.effort == Effort::Medium, "Médio" }
                option { value: "high", selected: current.effort == Effort::High, "Alto" }
            }
            label { r#for: "{id}-timeout", "Tempo limite (segundos)" }
            input {
                id: "{id}-timeout",
                inputmode: "numeric",
                initial_value: "{seconds}",
                oninput: move |event| seconds.set(event.value()),
            }
            button { r#type: "submit", "Salvar" }
        }
    }
}
