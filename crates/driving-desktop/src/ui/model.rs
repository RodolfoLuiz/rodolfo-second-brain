use std::time::Duration;

use dioxus::prelude::*;

use super::Ctl;
use crate::model_host::{ModelOffer, ModelState};

const POLL: Duration = Duration::from_millis(250);

#[component]
pub fn ModelSection() -> Element {
    let ctl = use_context::<Ctl>();
    let mut state = use_signal(|| ctl.services().model.state());
    let mut asked = use_signal(|| false);
    let mut removing = use_signal(|| false);
    let offer: ModelOffer = use_hook(|| ctl.services().model.offer());
    use_future(move || async move {
        loop {
            tokio::time::sleep(POLL).await;
            let latest = ctl.services().model.state();
            if *state.peek() != latest {
                state.set(latest);
            }
        }
    });
    let current = state();
    let ready = current == ModelState::Installed;
    let failed = matches!(current, ModelState::Failed { .. });
    let idle = current == ModelState::Absent || failed;
    rsx! {
        section { id: "search-model",
            h2 { "Busca por significado" }
            if ready {
                p { id: "model-state", role: "status", "O modelo {offer.name} está instalado ({offer.size})." }
            } else {
                p { id: "model-state", role: "status",
                    "Indisponível: o modelo {offer.name} não está instalado. A busca por palavras não depende dele."
                }
            }
            if let ModelState::Failed { message } = &current {
                p { id: "model-problem", class: "problem", role: "alert", "{message}" }
            }
            if let ModelState::Downloading { progress } = &current {
                div { class: "row",
                    p { id: "model-progress", class: "grow", "Baixando: {progress}" }
                    button { id: "model-cancel", onclick: move |_| ctl.services().model.cancel(), "Cancelar download" }
                }
            }
            if idle && !asked() {
                button { id: "model-offer", onclick: move |_| asked.set(true),
                    if failed { "Tentar de novo…" } else { "Baixar modelo…" }
                }
            }
            if idle && asked() {
                div { id: "model-confirm", role: "group", aria_label: "Confirmar o download",
                    dl {
                        dt { "Tamanho" }
                        dd { "{offer.size}" }
                        dt { "Origem" }
                        dd { "{offer.source} (revisão {offer.revision})" }
                        dt { "Licença" }
                        dd { "{offer.license}" }
                    }
                    div { class: "row",
                        button {
                            id: "model-download",
                            onclick: move |_| {
                                asked.set(false);
                                ctl.services().model.download();
                                state.set(ctl.services().model.state());
                            },
                            "Baixar agora"
                        }
                        button { onmounted: super::controller::focus, onclick: move |_| asked.set(false), "Não baixar" }
                    }
                }
            }
            if ready && ctl.indexing() {
                div { class: "row",
                    p { class: "grow", role: "status", "Indexando o conteúdo sincronizado…" }
                    button { onclick: move |_| ctl.cancel_indexing(), "Cancelar indexação" }
                }
            }
            if ready && !removing() {
                button { id: "model-remove", onclick: move |_| removing.set(true), "Remover o modelo do computador" }
            }
            if ready && removing() {
                div { id: "model-removal", role: "group", aria_label: "Confirmar a remoção",
                    p { "Para voltar a usar a busca por significado será preciso baixar {offer.size} de novo." }
                    div { class: "row",
                        button {
                            onmounted: super::controller::focus,
                            onclick: move |_| removing.set(false),
                            "Manter o modelo"
                        }
                        button {
                            onclick: move |_| {
                                removing.set(false);
                                if let Err(message) = ctl.services().model.remove() {
                                    ctl.warn(message);
                                }
                                state.set(ctl.services().model.state());
                            },
                            "Remover"
                        }
                    }
                }
            }
        }
    }
}
