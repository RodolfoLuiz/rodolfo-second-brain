use std::sync::Arc;
use std::time::Duration;

use dioxus::prelude::*;

use super::controller::focus;
use super::{Action, Ctl, Screen};
use crate::backup_host::Cloud;
use crate::calendar_host::{Agenda, CalendarHost, CalendarOverview};
use crate::journal::{Subject, class_code};
use crate::wording::class_message;

const POLL: Duration = Duration::from_millis(150);

impl Ctl {
    pub(super) fn calendar_host(&self) -> Arc<dyn CalendarHost> {
        Arc::clone(&self.services().classes.calendar)
    }

    // Applied here, on the thread of the window, so it never competes with what the person is doing.
    pub(super) fn tick_calendar(self) {
        let host = self.calendar_host();
        if host.collect() {
            self.changed();
        }
        host.refresh_if_due();
    }
}

pub(super) fn use_calendar(ctl: Ctl) -> CalendarOverview {
    let mut overview = use_signal(|| ctl.calendar_host().overview());
    use_future(move || async move {
        loop {
            tokio::time::sleep(POLL).await;
            let latest = ctl.calendar_host().overview();
            if *overview.peek() != latest {
                overview.set(latest);
            }
        }
    });
    overview()
}

#[component]
pub(super) fn Progress(state: CalendarOverview) -> Element {
    let ctl = use_context::<Ctl>();
    rsx! {
        if let Some(working) = state.working {
            div { class: "alert info", role: "status", id: "calendar-working",
                p { "{working}" }
                if state.cancellable {
                    div { class: "row",
                        button { onclick: move |_| ctl.calendar_host().cancel(), "Cancelar" }
                    }
                }
            }
        } else if let Some(report) = state.report {
            div {
                class: if report.failure { "alert" } else { "alert info" },
                role: if report.failure { "alert" } else { "status" },
                id: "calendar-report",
                p { "{report.text}" }
            }
        }
    }
}

fn choose(ctl: Ctl, id: &str, chosen: bool) {
    let services = ctl.services();
    let classes = services.classes();
    let outcome = classes.selected_calendars().and_then(|mut selected| {
        selected.retain(|held| held != id);
        if chosen {
            selected.push(id.to_owned());
        }
        let selected: Vec<&str> = selected.iter().map(String::as_str).collect();
        classes.select_calendars(&selected)
    });
    match outcome {
        Ok(()) => {
            ctl.changed();
            ctl.calendar_host().refresh();
        }
        Err(error) => {
            services
                .journal
                .record("calendar.choose", Subject::App, class_code(&error));
            ctl.warn(class_message(&error));
        }
    }
}

#[component]
pub fn Calendar() -> Element {
    let ctl = use_context::<Ctl>();
    ctl.watch_data();
    let state = use_calendar(ctl);
    // Asked once, as soon as nothing else is using the calendar.
    use_future(move || async move {
        loop {
            let host = ctl.calendar_host();
            let seen = host.overview();
            if seen.link != Cloud::Connected || seen.calendars.is_some() {
                break;
            }
            if seen.working.is_none() {
                host.list();
                break;
            }
            tokio::time::sleep(POLL).await;
        }
    });
    let status = match state.link {
        Cloud::NoClient => "sem cliente OAuth configurado",
        Cloud::Disconnected => "desconectado",
        Cloud::Connected => "conectado",
        Cloud::Reconnect => "é preciso reconectar",
        Cloud::VaultFailed => "não foi possível ler o cofre de credenciais do Windows",
    };
    let busy = state.working.is_some();
    let connected = state.link == Cloud::Connected;
    let connectable = matches!(state.link, Cloud::Disconnected | Cloud::Reconnect);
    let selected = ctl.services().classes().selected_calendars().unwrap_or_default();
    let mut calendars = state.calendars.clone().unwrap_or_default();
    // A chosen calendar that the account does not list can still be let go.
    for id in &selected {
        if state.calendars.is_some() && calendars.iter().all(|one| one.id != *id) {
            calendars.push(Agenda {
                id: id.clone(),
                name: "Agenda que esta conta não mostra".to_owned(),
            });
        }
    }
    rsx! {
        div { class: "page",
            div { class: "row",
                h1 { class: "grow", "Agenda do Google" }
                button { onmounted: focus, onclick: move |_| ctl.request(Action::Go(Screen::Settings)),
                    "Voltar às Configurações" }
            }
            p { class: "muted",
                "O app só lê a agenda: nunca cria, altera nem exclui eventos. De cada evento guarda título e horário." }
            p { id: "calendar-status", "Google: {status}" }
            Progress { state: state.clone() }
            if state.link == Cloud::NoClient {
                p { class: "muted",
                    "A agenda usa o mesmo cliente OAuth do backup (passo a passo em docs/google.md)." }
                div { class: "row",
                    button { onclick: move |_| ctl.request(Action::Go(Screen::Backup)), "Configurar o cliente OAuth" }
                }
            }
            div { class: "row",
                if connectable {
                    button { class: "primary", disabled: busy, onclick: move |_| ctl.calendar_host().connect(),
                        "Conectar ao Google" }
                }
                if connected {
                    button { class: "primary", disabled: busy || selected.is_empty(),
                        onclick: move |_| ctl.calendar_host().refresh(), "Atualizar agora" }
                }
                if connected || state.link == Cloud::Reconnect {
                    button { class: "danger", disabled: busy, onclick: move |_| ctl.calendar_host().disconnect(),
                        "Desconectar" }
                }
            }
            if connected {
                h2 { "Agendas das aulas" }
                ul { class: "list", id: "calendars",
                    for calendar in calendars {
                        li { key: "{calendar.id}",
                            label { class: "grow",
                                input {
                                    r#type: "checkbox",
                                    aria_label: "{calendar.name}",
                                    checked: selected.contains(&calendar.id),
                                    disabled: busy,
                                    onchange: move |event| choose(ctl, &calendar.id, event.checked()),
                                }
                                " {calendar.name}"
                            }
                        }
                    }
                }
                if let Some(updated) = state.updated {
                    p { class: "muted", id: "calendar-updated", "Última leitura: {updated}" }
                }
                p { class: "muted",
                    "Quais aulas entram em cada estudo se decide em Aulas, dentro do estudo, por regras de título." }
            }
        }
    }
}
