#![cfg(test)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use adapter_google::{Browser, BrowserFailed, Endpoints, ThreadWait};
use adapter_sqlite::Database;
use adapter_system::{DataRoot, FsBlobStore, UuidV7Generator};
use app::{BackupCenter, BackupParts, CalendarCenter, GoogleSetup, LiveClassNotes, SpacesClasses, open_data};
use classes::ClassRepository;
use driving_desktop::backup_host::{BackupHost, Cloud};
use driving_desktop::calendar_host::CalendarHost;
use driving_desktop::journal::{Journal, Subject};
use kernel::{Clock, IdGenerator};
use notes::{Reach, ReachError, SpaceReach};
use tempfile::TempDir;
use testkit::{FakeClock, FakeGoogle, InMemorySecretStore};
use time::macros::{datetime, offset};

const AULAS: &str = "aulas";

struct FakeBrowser(Arc<FakeGoogle>);

impl Browser for FakeBrowser {
    fn open(&self, url: &str) -> Result<(), BrowserFailed> {
        let redirect = self.0.authorize(url);
        thread::spawn(move || {
            let rest = redirect.trim_start_matches("http://");
            let (authority, path) = rest.split_once('/').expect("redirect");
            let mut stream = TcpStream::connect(authority).expect("connect");
            write!(stream, "GET /{path} HTTP/1.1\r\nHost: {authority}\r\n\r\n").expect("write");
            let _ = stream.read_to_end(&mut Vec::new());
        });
        Ok(())
    }
}

struct Silent;

impl Journal for Silent {
    fn record(&self, _operation: &'static str, _subject: Subject, _outcome: &'static str) {}
}

struct NoReach;

impl SpaceReach for NoReach {
    fn reach(&self, _space: kernel::SpaceId) -> Result<Reach, ReachError> {
        Err(ReachError::NotFound)
    }
}

struct World {
    _dir: TempDir,
    database: Database,
    google: Arc<FakeGoogle>,
    center: CalendarCenter,
    clock: Arc<FakeClock>,
}

fn idle(center: &CalendarCenter) {
    let started = Instant::now();
    while center.overview().working.is_some() {
        assert!(started.elapsed() < Duration::from_secs(20), "still working");
        thread::sleep(Duration::from_millis(5));
    }
}

// Connected, with one calendar chosen and one class in it, not read yet.
fn world() -> World {
    let dir = tempfile::tempdir().expect("tempdir");
    let data = DataRoot::new(dir.path().to_owned());
    let database = open_data(&data).expect("data");
    let time = Arc::new(FakeClock::new(datetime!(2026-03-10 12:00 UTC), offset!(-3)));
    let clock: Arc<dyn Clock> = time.clone();
    let ids: Arc<dyn IdGenerator> = Arc::new(UuidV7Generator::new(clock.clone()));
    let google = Arc::new(FakeGoogle::start());
    google.add_calendar(AULAS, "Aulas");
    google.put_event(AULAS, "a", "ML T1", "2026-03-11T13:00:00Z", "2026-03-11T14:00:00Z");
    let backup = BackupCenter::new(BackupParts {
        data: data.clone(),
        database: database.clone(),
        clock: clock.clone(),
        ids: ids.clone(),
        journal: Arc::new(Silent),
        google: GoogleSetup {
            endpoints: Endpoints::loopback(google.port()),
            secrets: Arc::new(InMemorySecretStore::default()),
            browser: Arc::new(FakeBrowser(google.clone())),
            wait: Arc::new(|cancel| Arc::new(ThreadWait::new(cancel))),
        },
    });
    backup.save_client("cliente.apps.googleusercontent.com", "segredo");
    let center = CalendarCenter::new(
        backup,
        Arc::new(database.classes()),
        Arc::new(SpacesClasses(Arc::new(database.spaces()))),
        Arc::new(LiveClassNotes {
            repository: Arc::new(database.notes()),
            reach: Arc::new(NoReach),
            blobs: Arc::new(FsBlobStore::new(data.blobs())),
            clock: clock.clone(),
            ids: ids.clone(),
        }),
        clock,
        ids,
        Arc::new(Silent),
    );
    center.connect();
    idle(&center);
    assert_eq!(center.overview().link, Cloud::Connected);
    center.collect();
    database
        .classes()
        .replace_calendars(&[classes::SelectedCalendar {
            id: AULAS.to_owned(),
            cursor: None,
            until: None,
        }])
        .expect("calendar");
    World {
        _dir: dir,
        database,
        google,
        center,
        clock: time,
    }
}

fn events(world: &World) -> usize {
    world.database.classes().events().expect("events").len()
}

#[test]
fn a_leitura_roda_ao_lado_e_so_grava_quando_a_janela_recolhe() {
    let world = world();

    world.center.refresh();
    idle(&world.center);

    assert!(world.center.busy(), "what was read still has to be written");
    assert_eq!(events(&world), 0);
    assert!(world.center.collect());
    assert_eq!(events(&world), 1);
    assert!(!world.center.busy());
    assert!(world.center.overview().updated.is_some());
}

#[test]
fn ao_fechar_o_app_a_leitura_e_abandonada() {
    let world = world();
    world
        .google
        .respond("GET /calendar", 503, "backendError", None, usize::MAX);
    world.center.refresh();

    world.center.shutdown();
    idle(&world.center);

    assert!(!world.center.busy());
    assert!(!world.center.collect());
    assert_eq!(events(&world), 0);
    world.center.refresh();
    assert!(
        world.center.overview().working.is_none(),
        "nothing starts after closing"
    );
}

fn lists(world: &World) -> usize {
    let requests = world.google.requests();
    let lists = requests.iter().filter(|one| one.path.ends_with("/events"));
    lists.count()
}

#[test]
fn a_cancelled_reading_does_not_blame_the_network() {
    let world = world();
    world
        .google
        .respond("GET /calendar", 503, "backendError", None, usize::MAX);
    world.center.refresh();
    let started = Instant::now();
    while lists(&world) == 0 {
        assert!(started.elapsed() < Duration::from_secs(20), "never asked");
        thread::sleep(Duration::from_millis(5));
    }

    world.center.cancel();
    idle(&world.center);

    let report = world.center.overview().report.expect("report");
    assert_eq!(report.text, "Leitura da agenda cancelada.");
    assert!(!report.failure);
    assert!(!world.center.collect());
    assert_eq!(events(&world), 0);
}

#[test]
fn the_calendar_is_read_again_every_half_hour() {
    let world = world();
    let due = |after: time::Duration| {
        world.clock.advance(after);
        world.center.refresh_if_due();
        idle(&world.center);
        world.center.collect();
        lists(&world)
    };

    let first = due(time::Duration::ZERO);
    assert_eq!(events(&world), 1);
    assert_eq!(due(time::Duration::minutes(29)), first);
    assert_eq!(due(time::Duration::seconds(59)), first);
    assert!(due(time::Duration::seconds(1)) > first);
}

#[test]
fn a_cancelled_list_of_calendars_does_not_blame_the_network_either() {
    let world = world();
    world
        .google
        .respond("GET /calendar", 503, "backendError", None, usize::MAX);
    let asked = world.google.requests().len();
    world.center.list();
    let started = Instant::now();
    while world.google.requests().len() == asked {
        assert!(started.elapsed() < Duration::from_secs(20), "never asked");
        thread::sleep(Duration::from_millis(5));
    }

    world.center.cancel();
    idle(&world.center);

    let report = world.center.overview().report.expect("report");
    assert_eq!(report.text, "Leitura da agenda cancelada.");
    assert!(!report.failure);
}
