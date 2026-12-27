#![cfg(test)]

mod support;

use std::time::Duration;

use adapter_google::{Cancellation, Feature, GoogleCalendar, Status};
use classes::{CalendarError, CalendarSource, Delta, Occurrence, Window};
use support::World;
use testkit::Recorded;
use time::macros::datetime;

const AULAS: &str = "aulas+1@group.calendar.google.invalid";

fn window() -> Window {
    Window {
        from: datetime!(2026-11-26 12:00 UTC),
        until: datetime!(2027-03-26 12:00 UTC),
    }
}

fn connected() -> World {
    let world = World::new();
    world.connect(Feature::Calendar);
    world.google.add_calendar(AULAS, "Aulas");
    world
}

fn source(world: &World) -> GoogleCalendar {
    GoogleCalendar::new(
        world.auth.clone(),
        world.clock.clone(),
        world.wait.clone(),
        Cancellation::default(),
    )
}

fn class(world: &World, id: &str, title: &str, day: u8) {
    let start = format!("2027-01-{day:02}T13:00:00Z");
    let end = format!("2027-01-{day:02}T15:00:00Z");
    world.google.put_event(AULAS, id, title, &start, &end);
}

fn read(world: &World, cursor: Option<&str>) -> Result<Delta, CalendarError> {
    source(world).changes(AULAS, window(), cursor)
}

fn names(delta: &Delta) -> Vec<&str> {
    delta.changed.iter().map(|one| one.event.as_str()).collect()
}

fn calendar_requests(world: &World) -> Vec<Recorded> {
    let all = world.google.requests();
    all.into_iter()
        .filter(|request| request.path.starts_with("/calendar/"))
        .collect()
}

#[test]
fn permissao_solicitada() {
    let world = World::new();
    let browser = world.browser();

    world
        .auth
        .connect(Feature::Calendar, &browser, &Cancellation::default(), support::TIMEOUT)
        .expect("connect");

    let url = browser.url();
    let scope = url.split('&').find(|pair| pair.starts_with("scope="));
    assert_eq!(
        scope,
        Some("scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fcalendar.readonly")
    );
    assert!(!url.contains("include_granted_scopes"));
}

#[test]
fn as_agendas_vem_de_todas_as_paginas() {
    let world = connected();
    world.google.add_calendar("outra@exemplo.invalid", "Outra");
    world.google.set_page_size(1);

    let found = source(&world).calendars().expect("calendars");

    let found: Vec<(&str, &str)> = found.iter().map(|one| (one.id.as_str(), one.name.as_str())).collect();
    assert_eq!(found, [(AULAS, "Aulas"), ("outra@exemplo.invalid", "Outra")]);
}

#[test]
fn a_leitura_completa_traz_so_o_que_o_app_usa() {
    let world = connected();
    class(&world, "serie_1", "ML\u{0}\n <b>T1</b>", 5);
    world
        .google
        .put_event(AULAS, "feriado", "Feriado", "2027-01-20", "2027-01-21");
    world.google.put_event(
        AULAS,
        "antiga",
        "Antiga",
        "2026-01-05T13:00:00Z",
        "2026-01-05T14:00:00Z",
    );

    let delta = read(&world, None).expect("read");

    let expected = [
        Occurrence {
            event: "feriado".to_owned(),
            title: "Feriado".to_owned(),
            start: datetime!(2027-01-20 00:00 UTC),
            end: datetime!(2027-01-21 00:00 UTC),
            all_day: true,
        },
        Occurrence {
            event: "serie_1".to_owned(),
            title: "ML <b>T1</b>".to_owned(),
            start: datetime!(2027-01-05 13:00 UTC),
            end: datetime!(2027-01-05 15:00 UTC),
            all_day: false,
        },
    ];
    assert_eq!(delta.changed, expected);
    assert!(delta.removed.is_empty());
    assert!(delta.cursor.is_some());
    assert!(!format!("{delta:?}").contains("sentinela"));
    let asked = &calendar_requests(&world)[0];
    let query = |key: &str| asked.query.get(key).map(String::as_str).unwrap_or_default();
    assert_eq!((query("singleEvents"), query("timeZone")), ("true", "UTC"));
    assert_eq!(query("timeMin"), "2026-11-26T12:00:00Z");
    assert_eq!(query("timeMax"), "2027-03-26T12:00:00Z");
    assert!(query("fields").contains("summary"));
    for unused in ["description", "attendees", "creator", "organizer", "location"] {
        assert!(!query("fields").contains(unused), "{unused}");
    }
}

#[test]
fn a_leitura_incremental_traz_remarcacao_exclusao_e_recorrencia() {
    let world = connected();
    for (id, day) in [("serie_1", 4), ("serie_2", 11), ("serie_3", 18)] {
        class(&world, id, "ML", day);
    }
    let cursor = read(&world, None).expect("first").cursor.expect("cursor");

    class(&world, "serie_2", "ML", 13);
    world.google.cancel_event(AULAS, "serie_3");
    class(&world, "serie_4", "ML", 25);
    let delta = read(&world, Some(&cursor)).expect("second");

    assert_eq!(names(&delta), ["serie_2", "serie_4"]);
    assert_eq!(delta.changed[0].start, datetime!(2027-01-13 13:00 UTC));
    assert_eq!(delta.removed, ["serie_3"]);
    assert_ne!(delta.cursor.as_ref(), Some(&cursor));
    let asked = calendar_requests(&world);
    let asked = &asked.last().expect("asked").query;
    assert_eq!(asked.get("syncToken"), Some(&cursor));
    assert!(!asked.contains_key("timeMin") && !asked.contains_key("timeMax"));
    let quiet = read(&world, delta.cursor.as_deref()).expect("third");
    assert!(quiet.changed.is_empty() && quiet.removed.is_empty());
}

#[test]
fn o_marcador_vencido_pede_leitura_completa() {
    let world = connected();
    let cursor = read(&world, None).expect("first").cursor.expect("cursor");
    world.google.expire_sync_tokens();

    assert_eq!(read(&world, Some(&cursor)), Err(CalendarError::CursorExpired));
}

#[test]
fn as_paginas_sao_juntadas_e_uma_queda_no_meio_nao_entrega_metade() {
    let world = connected();
    for day in 1..=5 {
        class(&world, &format!("e{day}"), "ML", day);
    }
    world.google.set_page_size(2);

    world.google.drop_calendar_pages(1);
    let recovered = read(&world, None).expect("one drop is retried");
    assert_eq!(names(&recovered), ["e1", "e2", "e3", "e4", "e5"]);

    world.google.drop_calendar_pages(usize::MAX);
    assert_eq!(read(&world, None), Err(CalendarError::Unavailable));
}

#[test]
fn resposta_malformada_e_recusada_inteira() {
    let world = connected();
    let without_end = r#"{"items":[{"id":"a","start":{"date":"2027-01-01"}}],"nextSyncToken":"s"}"#;
    let without_id = r#"{"items":[{"status":"cancelled"}],"nextSyncToken":"s"}"#;
    let without_token = r#"{"items":[]}"#;
    let bad_date = r#"{"items":[{"id":"a","start":{"date":"ontem"},"end":{"date":"hoje"}}],"nextSyncToken":"s"}"#;
    for body in ["<html>", "[]", without_end, without_id, without_token, bad_date] {
        world.google.garble_calendar(body);
        assert_eq!(read(&world, None), Err(CalendarError::Failed), "{body}");
    }
}

#[test]
fn o_limite_de_uso_e_repetido_com_espera_crescente_e_com_fim() {
    let world = connected();
    class(&world, "a", "ML", 5);
    let list = "GET /calendar/v3/calendars";
    world.google.respond(list, 403, "rateLimitExceeded", None, 1);
    world.google.respond(list, 429, "usageLimits", Some("30"), 1);
    world.google.respond(list, 503, "backendError", None, 1);

    assert_eq!(read(&world, None).expect("retried").changed.len(), 1);
    let waits = world.wait.waits();
    assert_eq!(waits.len(), 3);
    assert!(waits[0] >= Duration::from_secs(1) && waits[0] < Duration::from_secs(2));
    assert!(waits[1] >= Duration::from_secs(30));

    let before = calendar_requests(&world).len();
    world.google.respond(list, 429, "usageLimits", None, usize::MAX);
    assert_eq!(read(&world, None), Err(CalendarError::Unavailable));
    assert_eq!(calendar_requests(&world).len() - before, 6);

    world.google.heal();
    let before = calendar_requests(&world).len();
    world.google.respond(list, 403, "quotaExceeded", None, usize::MAX);
    assert_eq!(read(&world, None), Err(CalendarError::Unavailable));
    assert_eq!(calendar_requests(&world).len() - before, 1);
}

#[test]
fn a_autorizacao_revogada_pede_para_reconectar() {
    let world = connected();
    world.google.revoke_all();

    assert_eq!(read(&world, None), Err(CalendarError::ReconnectRequired));
    assert_eq!(world.auth.status(Feature::Calendar), Ok(Status::ReconnectRequired));
    assert_eq!(source(&world).calendars(), Err(CalendarError::ReconnectRequired));
}

#[test]
fn um_evento_so_pode_ser_consultado_onde_estiver() {
    let world = connected();
    class(&world, "a", "ML", 5);
    class(&world, "b", "ML", 6);
    world.google.cancel_event(AULAS, "b");
    let source = source(&world);

    let found = source.event(AULAS, "a").expect("found").expect("exists");

    assert_eq!(found.start, datetime!(2027-01-05 13:00 UTC));
    assert_eq!(source.event(AULAS, "b"), Ok(None));
    assert_eq!(source.event(AULAS, "nunca"), Ok(None));
}

#[test]
fn o_adaptador_so_le_a_agenda() {
    let world = connected();
    class(&world, "a", "ML", 5);
    let source = source(&world);
    source.calendars().expect("calendars");
    let cursor = read(&world, None).expect("read").cursor.expect("cursor");
    read(&world, Some(&cursor)).expect("again");
    source.event(AULAS, "a").expect("event");

    let requests = world.google.requests();

    assert!(calendar_requests(&world).len() >= 4);
    for request in requests {
        let authorization = request.path == "/token" || request.path == "/revoke";
        assert!(
            authorization || request.method == "GET",
            "{} {}",
            request.method,
            request.path
        );
    }
}

#[test]
fn cancelada_a_leitura_nao_sai_do_computador() {
    let world = connected();
    let cancel = Cancellation::default();
    let source = GoogleCalendar::new(
        world.auth.clone(),
        world.clock.clone(),
        world.wait.clone(),
        cancel.clone(),
    );
    cancel.cancel();

    assert_eq!(source.calendars(), Err(CalendarError::Unavailable));
    assert!(calendar_requests(&world).is_empty());
}
