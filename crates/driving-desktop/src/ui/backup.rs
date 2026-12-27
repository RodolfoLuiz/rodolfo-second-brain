use std::sync::Arc;
use std::time::Duration;

use dioxus::prelude::*;
use dioxus_desktop::{WindowCloseBehaviour, window};

use super::controller::focus;
use super::{Ctl, Screen};
use crate::backup_host::{BackupHost, Cloud, Listing, Overview, Place};
use crate::journal::Subject;

const POLL: Duration = Duration::from_millis(150);

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Reverting {
    pub id: String,
    pub when: String,
}

impl Ctl {
    pub(super) fn backup_host(&self) -> Arc<dyn BackupHost> {
        Arc::clone(&self.services().backup)
    }

    // Escape closes the confirmation before it leaves the screen.
    pub(super) fn close_backup_layer(mut self) -> bool {
        if self.reverting.peek().is_some() {
            self.reverting.set(None);
            return true;
        }
        let host = self.backup_host();
        let ready = host.overview().ready.is_some();
        if ready {
            host.discard();
        }
        ready
    }

    // The exchange swaps the database under every thread still using it.
    fn exchange_data(self, run: impl FnOnce(&dyn BackupHost) -> Result<(), String>) {
        let host = self.backup_host();
        let tuning = self.services().tuning.clone();
        // Held until the app restarts, so that no training starts over the data being swapped.
        let hold = tuning.hold();
        let done = if self.working() || hold.is_none() {
            host.discard();
            Err(
                "Há cards sendo gerados, livros sendo importados, conteúdo sendo indexado para a busca, a agenda \
                 sendo lida ou o modelo de memória sendo ajustado: espere terminar, ou cancele, antes de trocar os \
                 dados."
                    .to_owned(),
            )
        } else {
            run(host.as_ref())
        };
        if let Err(reason) = done {
            self.warn(reason);
            return;
        }
        self.calendar_host().shutdown();
        tuning.shutdown();
        host.shutdown();
        host.relaunch();
        self.services().journal.record("app.close", Subject::App, "relaunch");
        let window = window();
        window.set_close_behavior(WindowCloseBehaviour::WindowCloses);
        window.close();
    }
}

#[component]
pub fn Backup() -> Element {
    let ctl = use_context::<Ctl>();
    let mut overview = use_signal(|| ctl.backup_host().overview());
    let mut refresh = move || {
        let latest = ctl.backup_host().overview();
        if *overview.peek() != latest {
            overview.set(latest);
        }
    };
    use_future(move || async move {
        loop {
            tokio::time::sleep(POLL).await;
            refresh();
        }
    });
    let state = overview();
    rsx! {
        div { class: "page",
            div { class: "row",
                h1 { class: "grow", "Backup e restauração" }
                button { onmounted: focus, onclick: move |_| ctl.request(super::Action::Go(Screen::Settings)),
                    "Voltar às Configurações" }
            }
            p { class: "muted",
                "O backup leva o banco, os livros e as imagens. Credenciais e registros ficam de fora." }
            Status { state: state.clone() }
            Folder { state: state.clone() }
            Drive { state: state.clone() }
            Earlier { state: state.clone() }
        }
        Confirmation { state }
    }
}

#[component]
fn Status(state: Overview) -> Element {
    let ctl = use_context::<Ctl>();
    rsx! {
        if let Some(working) = state.working {
            div { class: "alert info", role: "status", id: "backup-working",
                p { "{working}" }
                if state.cancellable {
                    div { class: "row",
                        button { onclick: move |_| ctl.backup_host().cancel(), "Cancelar" }
                    }
                }
            }
        } else if let Some(report) = state.report {
            div {
                class: if report.failure { "alert" } else { "alert info" },
                role: if report.failure { "alert" } else { "status" },
                id: "backup-report",
                p { "{report.text}" }
            }
        }
    }
}

#[component]
fn Folder(state: Overview) -> Element {
    let ctl = use_context::<Ctl>();
    let busy = state.working.is_some();
    let last = state.last_folder.clone().unwrap_or_else(|| "nenhum ainda".to_owned());
    rsx! {
        h2 { "Em uma pasta deste computador" }
        div { class: "row",
            label { r#for: "backup-folder", "Pasta" }
            input {
                id: "backup-folder",
                class: "grow",
                placeholder: "Caminho completo de uma pasta fora dos dados do app",
                value: "{state.folder}",
                onchange: move |event| ctl.backup_host().set_folder(&event.value()),
            }
            button {
                disabled: busy,
                onclick: move |_| async move {
                    let dialog = rfd::AsyncFileDialog::new().set_parent(&*window().window);
                    if let Some(chosen) = dialog.pick_folder().await {
                        ctl.backup_host().set_folder(&chosen.path().display().to_string());
                    }
                },
                "Escolher pasta…"
            }
        }
        div { class: "row",
            button { class: "primary", disabled: busy, id: "back-up-folder",
                onclick: move |_| ctl.backup_host().back_up(Place::Folder), "Fazer backup agora" }
            button { disabled: busy, id: "list-folder", onclick: move |_| ctl.backup_host().list(Place::Folder),
                "Ver backups da pasta" }
        }
        p { class: "muted", id: "last-folder", "Último backup concluído: {last}" }
        Backups { listing: state.listing, place: Place::Folder, busy }
    }
}

#[component]
fn Drive(state: Overview) -> Element {
    let ctl = use_context::<Ctl>();
    let busy = state.working.is_some();
    let last = state.last_drive.clone().unwrap_or_else(|| "nenhum ainda".to_owned());
    let status = match state.cloud {
        Cloud::NoClient => "sem cliente OAuth configurado",
        Cloud::Disconnected => "desconectado",
        Cloud::Connected => "conectado",
        Cloud::Reconnect => "é preciso reconectar",
        Cloud::VaultFailed => "não foi possível ler o cofre de credenciais do Windows",
    };
    let connected = state.cloud == Cloud::Connected;
    let connectable = matches!(state.cloud, Cloud::Disconnected | Cloud::Reconnect);
    rsx! {
        h2 { "No Google Drive" }
        p { id: "google-status", "Google: {status}" }
        if state.cloud == Cloud::NoClient {
            p { class: "muted",
                "Para usar o Drive, crie o seu cliente OAuth no Google Cloud (passo a passo em docs/google.md) e \
                 informe os dois valores abaixo. O backup em pasta funciona sem isso." }
            Client { client_id: state.client_id.clone() }
        }
        div { class: "row",
            if connectable {
                button { class: "primary", disabled: busy, id: "connect", onclick: move |_| ctl.backup_host().connect(),
                    "Conectar ao Google" }
            }
            if connected {
                button { class: "primary", disabled: busy, id: "back-up-drive",
                    onclick: move |_| ctl.backup_host().back_up(Place::Drive), "Enviar backup agora" }
                button { disabled: busy, id: "list-drive", onclick: move |_| ctl.backup_host().list(Place::Drive),
                    "Ver backups do Drive" }
                button { class: "danger", disabled: busy, id: "disconnect",
                    onclick: move |_| ctl.backup_host().disconnect(), "Desconectar" }
            }
        }
        if state.cloud != Cloud::NoClient {
            p { class: "muted", id: "last-drive", "Último backup concluído: {last}" }
            p { class: "muted",
                "Com o app aberto, um backup é enviado quando o último concluído tem mais de 24 horas." }
        }
        if let Some(failure) = state.daily_failure {
            div { class: "alert", role: "alert", id: "daily-failure",
                p { "O backup diário falhou e será tentado de novo. {failure}" }
            }
        }
        Backups { listing: state.listing, place: Place::Drive, busy }
        if state.cloud != Cloud::NoClient {
            details {
                summary { "Trocar o cliente OAuth" }
                Client { client_id: state.client_id }
            }
        }
    }
}

#[component]
fn Client(client_id: String) -> Element {
    let ctl = use_context::<Ctl>();
    let mut id = use_signal(|| client_id);
    let mut secret = use_signal(String::new);
    rsx! {
        form {
            onsubmit: move |event| {
                event.prevent_default();
                ctl.backup_host().save_client(&id.peek(), &secret.peek());
                secret.set(String::new());
            },
            div { class: "row",
                label { r#for: "client-id", "Client ID" }
                input { id: "client-id", class: "grow", autocomplete: "off", value: "{id}",
                    oninput: move |event| id.set(event.value()) }
            }
            div { class: "row",
                label { r#for: "client-secret", "Client secret" }
                input { id: "client-secret", class: "grow", r#type: "password", autocomplete: "off",
                    value: "{secret}", oninput: move |event| secret.set(event.value()) }
            }
            div { class: "row",
                button { r#type: "submit", id: "save-client", "Salvar cliente" }
            }
        }
    }
}

#[component]
fn Backups(listing: Option<Listing>, place: Place, busy: bool) -> Element {
    let ctl = use_context::<Ctl>();
    let Some(listing) = listing.filter(|listing| listing.place == place) else {
        return rsx! {};
    };
    rsx! {
        if listing.backups.is_empty() {
            p { class: "muted", "Nenhum backup neste destino." }
        }
        ul { class: "list",
            for backup in listing.backups {
                li { key: "{backup.id}",
                    span { class: "grow", "{backup.when}" }
                    span { class: "muted", "{backup.size}" }
                    if backup.complete {
                        button { disabled: busy, aria_label: "Restaurar o backup de {backup.when}",
                            onclick: move |_| ctl.backup_host().prepare(place, &backup.id), "Restaurar…" }
                    } else {
                        span { class: "badge", "incompleto ou danificado" }
                    }
                }
            }
        }
    }
}

#[component]
fn Earlier(state: Overview) -> Element {
    let mut ctl = use_context::<Ctl>();
    if state.previous.is_empty() {
        return rsx! {};
    }
    rsx! {
        h2 { "Dados guardados antes de uma restauração" }
        ul { class: "list",
            for previous in state.previous {
                li { key: "{previous.id}",
                    span { class: "grow", "Guardados em {previous.when}" }
                    button { disabled: state.working.is_some(),
                        onclick: move |_| {
                            ctl.reverting.set(Some(Reverting { id: previous.id.clone(), when: previous.when.clone() }))
                        },
                        "Voltar aos dados anteriores" }
                }
            }
        }
    }
}

#[component]
fn Confirmation(state: Overview) -> Element {
    let mut ctl = use_context::<Ctl>();
    if let Some(ready) = state.ready {
        return rsx! {
            div { class: "overlay", role: "alertdialog", aria_label: "Restaurar backup", id: "confirm-restore",
                p { "Restaurar o backup de {ready.when}?" }
                dl {
                    dt { "Tamanho" }
                    dd { "{ready.size}" }
                    dt { "Conteúdo" }
                    dd { "{ready.contents}" }
                }
                p {
                    "Os dados atuais saem de uso, mas ficam guardados: para voltar atrás, use “Voltar aos dados \
                     anteriores” nesta tela." }
                p { class: "muted", "O app fecha, abre de novo com os dados do backup e pede para reconectar o Google." }
                div { class: "row",
                    button { onmounted: focus, onclick: move |_| ctl.backup_host().discard(), "Cancelar" }
                    button { class: "danger", id: "restore-now",
                        onclick: move |_| {
                            ctl.exchange_data(|host| host.restore());
                        },
                        "Restaurar e reabrir" }
                }
            }
        };
    }
    let Some(reverting) = ctl.reverting.read().clone() else {
        return rsx! {};
    };
    rsx! {
        div { class: "overlay", role: "alertdialog", aria_label: "Voltar aos dados anteriores", id: "confirm-revert",
            p { "Voltar aos dados guardados em {reverting.when}?" }
            p { class: "muted", "Os dados em uso agora também ficam guardados. O app fecha e abre de novo." }
            div { class: "row",
                button { onmounted: focus, onclick: move |_| ctl.reverting.set(None), "Cancelar" }
                button { class: "danger", id: "revert-now",
                    onclick: move |_| {
                        ctl.reverting.set(None);
                        ctl.exchange_data(|host| host.revert(&reverting.id));
                    },
                    "Voltar e reabrir" }
            }
        }
    }
}
