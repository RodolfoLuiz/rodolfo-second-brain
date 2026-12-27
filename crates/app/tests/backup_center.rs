#![cfg(test)]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use adapter_google::{Browser, BrowserFailed, Endpoints, Feature, GoogleAuth, ThreadWait, Wait};
use adapter_sqlite::Database;
use adapter_system::{DataRoot, FsBlobStore, UuidV7Generator};
use app::{BackupCenter, BackupParts, GoogleSetup, Waits, open_data};
use driving_desktop::backup_host::{BackupHost, Cloud, Overview, Place};
use driving_desktop::journal::{Journal, Subject};
use kernel::{BlobStore, Clock, Secret, SecretStore, SpaceId};
use notes::{NoteDraft, Notes, Ports};
use spaces::{SpaceKind, Spaces};
use tempfile::TempDir;
use testkit::{FakeClock, FakeGoogle, InMemorySecretStore};
use time::macros::{datetime, offset};

const CLIENT: &str = "cliente-de-teste.apps.googleusercontent.com";
const CLIENT_SECRET: &str = "segredo-do-cliente-de-teste";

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

struct NoWait;

impl Wait for NoWait {
    fn wait(&self, _duration: Duration) {}
}

#[derive(Default)]
struct Lines(Mutex<Vec<String>>);

impl Journal for Lines {
    fn record(&self, operation: &'static str, _subject: Subject, outcome: &'static str) {
        let mut lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        lines.push(format!("{operation} {outcome}"));
    }
}

struct World {
    data: DataRoot,
    database: Database,
    clock: Arc<FakeClock>,
    ids: Arc<UuidV7Generator>,
    google: Arc<FakeGoogle>,
    secrets: Arc<InMemorySecretStore>,
    journal: Arc<Lines>,
    center: BackupCenter,
    dir: TempDir,
}

impl World {
    fn new() -> Self {
        Self::waiting(Arc::new(|_| Arc::new(NoWait)))
    }

    fn waiting(wait: Waits) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let data = DataRoot::new(dir.path().join("app"));
        let database = open_data(&data).expect("data");
        let clock = Arc::new(FakeClock::new(datetime!(2026-03-10 12:00 UTC), offset!(-3)));
        let ids = Arc::new(UuidV7Generator::new(clock.clone() as Arc<dyn Clock>));
        let google = Arc::new(FakeGoogle::start());
        let secrets = Arc::new(InMemorySecretStore::default());
        let journal = Arc::new(Lines::default());
        fs::create_dir_all(dir.path().join("escolhida")).expect("folder");
        let center = BackupCenter::new(BackupParts {
            data: data.clone(),
            database: database.clone(),
            clock: clock.clone(),
            ids: ids.clone(),
            journal: journal.clone(),
            google: GoogleSetup {
                endpoints: Endpoints::loopback(google.port()),
                secrets: secrets.clone(),
                browser: Arc::new(FakeBrowser(google.clone())),
                wait,
            },
        });
        Self {
            dir,
            data,
            database,
            clock,
            ids,
            google,
            secrets,
            journal,
            center,
        }
    }

    fn folder(&self) -> PathBuf {
        self.dir.path().join("escolhida")
    }

    fn settled(&self) -> Overview {
        let started = Instant::now();
        loop {
            let overview = self.center.overview();
            if overview.working.is_none() {
                return overview;
            }
            assert!(started.elapsed() < Duration::from_secs(30), "{overview:?}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn connect(&self) {
        self.center.save_client(CLIENT, CLIENT_SECRET);
        self.center.connect();
        assert_eq!(self.settled().cloud, Cloud::Connected);
    }

    fn study(&self, name: &str) -> SpaceId {
        let spaces = self.database.spaces();
        let created = Spaces::new(&spaces, self.ids.as_ref()).create(SpaceKind::Study, name);
        created.expect("study").id
    }

    fn with_notes<T>(&self, run: impl FnOnce(Notes<'_>) -> T) -> T {
        let spaces = self.database.spaces();
        let spaces = Spaces::new(&spaces, self.ids.as_ref());
        let repository = self.database.notes();
        let reach = app::SpacesReach(spaces);
        let blobs = FsBlobStore::new(self.data.blobs());
        run(Notes::new(Ports {
            repository: &repository,
            reach: &reach,
            blobs: &blobs,
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        }))
    }

    fn note(&self, space: SpaceId, title: &str, body: &str) -> kernel::NoteId {
        self.with_notes(|notes| {
            let draft = NoteDraft { title, body, tags: &[] };
            notes.create(space, draft).expect("note").id
        })
    }

    fn titles(&self) -> Vec<String> {
        let connection = rusqlite::Connection::open(self.data.database()).expect("raw");
        let mut statement = connection
            .prepare("SELECT title FROM note ORDER BY title")
            .expect("sql");
        let rows = statement.query_map([], |row| row.get(0)).expect("rows");
        rows.map(|row| row.expect("title")).collect()
    }

    fn drive_backups(&self) -> usize {
        let files = self.google.files();
        files
            .iter()
            .filter(|file| file.name.ends_with("-manifest.json"))
            .count()
    }

    fn folder_backups(&self) -> usize {
        self.center.list(Place::Folder);
        self.settled().listing.expect("listing").backups.len()
    }

    fn back_up(&self, place: Place) -> Overview {
        self.center.back_up(place);
        self.settled()
    }

    fn ready_to_restore(&self) -> Overview {
        self.center.list(Place::Folder);
        let id = self.settled().listing.expect("listing").backups[0].id.clone();
        self.center.prepare(Place::Folder, &id);
        self.settled()
    }
}

fn failed(overview: &Overview, part: &str) {
    let report = overview.report.as_ref().expect("report");
    assert!(report.failure, "{report:?}");
    assert!(report.text.contains(part), "{report:?}");
}

fn succeeded(overview: &Overview) {
    let report = overview.report.as_ref().expect("report");
    assert!(!report.failure, "{report:?}");
}

#[test]
fn usuario_sem_google() {
    let world = World::new();
    let ml = world.study("ML");
    world.note(ml, "Gradiente", "antes");
    world.center.set_folder(&world.folder().display().to_string());
    assert_eq!(world.center.overview().cloud, Cloud::NoClient);

    let created = world.back_up(Place::Folder);

    succeeded(&created);
    assert!(created.last_folder.is_some());
    assert_eq!(world.folder_backups(), 1);
    world.note(ml, "Depois do backup", "x");
    let ready = world.ready_to_restore().ready.expect("ready");
    assert!(ready.contents.contains("1 nota"), "{ready:?}");
    world.center.restore().expect("restore");
    assert_eq!(world.titles(), ["Gradiente"]);
    assert_eq!(world.google.requests().len(), 0);
}

#[test]
fn backup_diario() {
    let world = World::new();
    let ml = world.study("ML");
    world.note(ml, "Gradiente", "texto");
    world.center.tick();
    assert_eq!(world.google.requests().len(), 0, "nothing before connecting");
    world.connect();

    world.center.start_every(Duration::from_millis(20));

    let started = Instant::now();
    while world.center.overview().last_drive.is_none() {
        assert!(started.elapsed() < Duration::from_secs(30));
        world.note(
            ml,
            &format!("Durante {}", started.elapsed().as_nanos()),
            "a edição segue",
        );
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(world.drive_backups(), 1);
    world.clock.advance(time::Duration::hours(23));
    thread::sleep(Duration::from_millis(100));
    assert_eq!(world.drive_backups(), 1);
    world
        .clock
        .advance(time::Duration::hours(1) + time::Duration::minutes(1));
    while world.drive_backups() < 2 {
        assert!(started.elapsed() < Duration::from_secs(60));
        thread::sleep(Duration::from_millis(10));
    }
    world.center.shutdown();
}

#[test]
fn falha_no_envio() {
    let world = World::new();
    world.study("ML");
    world.connect();
    world.center.tick();
    let before = world.settled();
    let first = before.last_drive.clone().expect("first");
    world.clock.advance(time::Duration::hours(25));
    for _ in 0..1000 {
        world.google.drop_upload_after(100);
    }

    world.center.tick();

    let after = world.settled();
    assert_eq!(after.last_drive.as_ref(), Some(&first));
    assert!(after.daily_failure.is_some(), "{after:?}");
    assert_eq!(world.drive_backups(), 1);
    world.google.heal();
    let requests = world.google.requests().len();
    world.center.tick();
    assert_eq!(world.google.requests().len(), requests, "waits before trying again");
    world.clock.advance(time::Duration::minutes(6));
    world.center.tick();
    let retried = world.settled();
    assert_eq!(world.drive_backups(), 2);
    assert_eq!(retried.daily_failure, None);
    assert_ne!(retried.last_drive, Some(first));
}

#[test]
fn sem_espaco_no_drive() {
    let world = World::new();
    let ml = world.study("ML");
    world.connect();
    succeeded(&world.back_up(Place::Drive));
    world.note(ml, "Nova", "conteúdo que não cabe");
    world.google.set_quota(1);

    let overview = world.back_up(Place::Drive);

    failed(&overview, "sem espaço");
    assert_eq!(world.drive_backups(), 1);
}

#[test]
fn destino_dentro_da_pasta_de_dados_e_recusado() {
    let world = World::new();
    let root = world.dir.path().join("app");
    fs::create_dir_all(root.join("data").join("sub")).expect("sub");
    let dotted = world.folder().join("..").join("app");
    let shouting = PathBuf::from(root.display().to_string().to_uppercase());
    for inside in [
        root.clone(),
        root.join("data"),
        root.join("data").join("sub"),
        dotted,
        shouting,
    ] {
        world.center.set_folder(&inside.display().to_string());

        let overview = world.back_up(Place::Folder);

        failed(&overview, "dentro da pasta de dados");
        assert!(!inside.join("rodolfo-second-brain-backup").exists(), "{inside:?}");
    }
    for unusable in ["", "relativa", "Z:\\nao\\existe\\mesmo"] {
        world.center.set_folder(unusable);
        assert!(world.back_up(Place::Folder).report.is_some_and(|report| report.failure));
    }
}

#[test]
fn arquivo_ausente_ou_corrompido_diz_o_livro_e_a_nota() {
    let world = World::new();
    let ml = world.study("ML");
    world.center.set_folder(&world.folder().display().to_string());
    let note = world.note(ml, "Curvas de erro", "");
    let image = world.with_notes(|notes| {
        notes
            .attach_image(note, "a.png", b"\x89PNG\r\n\x1a\nsintetica")
            .expect("image")
            .sha256
    });
    let blobs = FsBlobStore::new(world.data.blobs());
    let book = blobs.put(b"livro sintetico").expect("book");
    let raw = rusqlite::Connection::open(world.data.database()).expect("raw");
    raw.execute(
        "INSERT INTO book (sha256, size, title, authors, language) VALUES (?1, 15, 'Convexidade', '', NULL)",
        [book.to_string()],
    )
    .expect("book row");
    raw.execute(
        "INSERT INTO study_book (space_id, book_sha256, fallback_title, added_at) VALUES (?1, ?2, 'arquivo', 0)",
        [ml.to_string(), book.to_string()],
    )
    .expect("study row");
    fs::remove_file(world.data.blobs().join(book.to_string())).expect("remove");
    fs::write(world.data.blobs().join(image.to_string()), b"estragado").expect("corrupt");

    let overview = world.back_up(Place::Folder);

    failed(&overview, "o livro “Convexidade” (arquivo ausente)");
    failed(&overview, "uma imagem da nota “Curvas de erro” (arquivo corrompido)");
    assert_eq!(overview.last_folder, None);
    assert_eq!(world.folder_backups(), 0);
}

#[test]
fn restaurar_mostra_o_conteudo_guarda_a_copia_e_permite_voltar() {
    let world = World::new();
    let ml = world.study("ML");
    world.note(ml, "Gradiente", "antes");
    world.center.set_folder(&world.folder().display().to_string());
    world.connect();
    succeeded(&world.back_up(Place::Folder));
    world.note(ml, "Depois", "x");

    let overview = world.ready_to_restore();

    let ready = overview.ready.expect("ready");
    assert_eq!(ready.when, "10/03/2026 09:00");
    assert!(ready.size.ends_with("KB") || ready.size.ends_with("MB"), "{ready:?}");
    assert_eq!(
        ready.contents,
        "1 estudo ou projeto, 1 nota, 0 livros, 0 marcações, 0 cards, 0 revisões"
    );
    assert_eq!(
        world.titles(),
        ["Depois", "Gradiente"],
        "nothing changes before confirming"
    );
    world.center.discard();
    assert_eq!(world.settled().ready, None);
    assert!(world.center.restore().is_err());

    world.ready_to_restore();
    world.center.restore().expect("restore");

    assert_eq!(world.titles(), ["Gradiente"]);
    let after = world.center.overview();
    assert_eq!(after.cloud, Cloud::Reconnect);
    assert_eq!(after.previous.len(), 1);
    let notice = world.center.take_notice(false).expect("notice");
    assert!(notice.contains("Reconecte o Google"), "{notice}");
    assert!(notice.contains("Baixe o modelo de busca"), "{notice}");
    assert!(notice.contains("Voltar aos dados anteriores"), "{notice}");
    assert_eq!(world.center.take_notice(true), None);

    world.center.revert(&after.previous[0].id).expect("revert");
    assert_eq!(world.titles(), ["Depois", "Gradiente"]);
    let back = world.center.take_notice(true).expect("notice");
    assert!(back.contains("anteriores") && !back.contains("modelo"), "{back}");
}

#[test]
fn a_restauracao_com_os_dados_abertos_por_outro_programa_nao_muda_nada() {
    let world = World::new();
    let ml = world.study("ML");
    world.center.set_folder(&world.folder().display().to_string());
    succeeded(&world.back_up(Place::Folder));
    world.note(ml, "Depois", "x");
    world.ready_to_restore();
    let other = Database::open_held(&world.data.database()).expect("another program");

    let refused = world.center.restore();

    let reason = refused.expect_err("refused");
    assert!(reason.contains("Nada foi alterado"), "{reason}");
    assert_eq!(world.titles(), ["Depois"]);
    world.note(ml, "O app continua funcionando", "x");
    drop(other);
}

#[test]
fn desconectar_avisa_a_revogacao_nao_confirmada_e_a_perda_da_agenda() {
    let world = World::new();
    world.connect();
    succeeded(&world.back_up(Place::Drive));
    world.center.list(Place::Drive);
    assert!(world.settled().listing.is_some());
    world.google.fail_revocation(503);
    world.center.disconnect();
    let unconfirmed = world.settled();
    assert_eq!(unconfirmed.listing, None, "nothing to restore without the account");
    assert_eq!(unconfirmed.cloud, Cloud::Disconnected);
    failed(&unconfirmed, "não confirmou a revogação");

    let world = World::new();
    world.connect();
    let auth = GoogleAuth::new(
        Endpoints::loopback(world.google.port()),
        CLIENT.to_owned(),
        world.secrets.clone(),
        world.clock.clone(),
    );
    let cancel = adapter_google::Cancellation::default();
    auth.connect(
        Feature::Calendar,
        &FakeBrowser(world.google.clone()),
        &cancel,
        Duration::from_secs(20),
    )
    .expect("calendar");
    world.center.disconnect();
    let lost = world.settled();
    failed(&lost, "A agenda também perdeu o acesso");
}

#[test]
fn drive_ocupado_e_relatado() {
    let world = World::new();
    world.connect();
    succeeded(&world.back_up(Place::Drive));
    let mine = world.google.files();
    let folder = mine
        .iter()
        .find(|file| file.mime == "application/vnd.google-apps.folder")
        .expect("folder");
    let mut lock = folder.clone();
    lock.mime = "application/octet-stream".to_owned();
    lock.name = "rodolfo-second-brain.lock".to_owned();
    lock.parents = vec![folder.id.clone()];
    lock.properties = [
        ("rsbApp", "backup"),
        ("rsbKey", "lock"),
        ("rsbHolder", "outro-computador"),
        ("rsbExpires", "4102444800"),
    ]
    .map(|(key, value)| (key.to_owned(), value.to_owned()))
    .into();
    world.google.insert(lock);

    let overview = world.back_up(Place::Drive);

    failed(&overview, "outro backup está usando");
    assert_eq!(world.drive_backups(), 1);
}

#[test]
fn sem_cliente_oauth_a_conexao_explica_e_o_resto_funciona() {
    let world = World::new();
    world.center.connect();
    failed(&world.settled(), "cliente OAuth");
    world.center.back_up(Place::Drive);
    failed(&world.settled(), "cliente OAuth");
    world.center.save_client(CLIENT, "");
    assert_eq!(
        world.center.overview().cloud,
        Cloud::NoClient,
        "the secret is required too"
    );
    world.center.save_client("", CLIENT_SECRET);
    assert_eq!(world.center.overview().cloud, Cloud::NoClient);
    world.center.save_client(CLIENT, CLIENT_SECRET);
    assert_eq!(world.center.overview().cloud, Cloud::Disconnected);
}

#[test]
fn credenciais_ficam_no_cofre_e_fora_da_tela_do_banco_e_do_registro() {
    let world = World::new();
    world.center.set_folder(&world.folder().display().to_string());
    world.connect();
    succeeded(&world.back_up(Place::Drive));
    let shown = format!("{:?}", world.center.overview());
    let logged = world
        .journal
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .join("\n");
    let stored = world.secrets.get("google.client_secret").expect("vault");
    assert_eq!(stored.as_ref().map(Secret::expose), Some(CLIENT_SECRET));
    let mut secrets = world.google.issued_tokens();
    secrets.push(CLIENT_SECRET.to_owned());
    let database = fs::read(world.data.database()).expect("database");
    let database = String::from_utf8_lossy(&database);
    assert!(logged.contains("backup.run ok"), "{logged}");
    for secret in secrets {
        assert!(!shown.contains(&secret) && !logged.contains(&secret) && !database.contains(&secret));
    }
}

#[test]
fn fechar_no_meio_solta_o_drive_e_a_abertura_marca_a_execucao_interrompida() {
    let world = World::waiting(Arc::new(|cancel| Arc::new(ThreadWait::new(cancel))));
    world.connect();
    world
        .google
        .respond("POST /upload/", 503, "backendError", Some("30"), 1000);
    world.center.back_up(Place::Drive);
    let started = Instant::now();
    while !world
        .google
        .requests()
        .iter()
        .any(|request| request.path.starts_with("/upload/"))
    {
        assert!(started.elapsed() < Duration::from_secs(30));
        thread::sleep(Duration::from_millis(5));
    }
    assert!(world.center.overview().working.is_some());

    let closing = Instant::now();
    world.center.shutdown();

    assert!(closing.elapsed() < Duration::from_secs(5), "{:?}", closing.elapsed());
    assert_eq!(world.center.overview().working, None);
    let held = world.google.files();
    assert!(
        !held.iter().any(|file| file.name == "rodolfo-second-brain.lock"),
        "{held:?}"
    );

    let raw = rusqlite::Connection::open(world.data.database()).expect("raw");
    raw.execute(
        "INSERT INTO backup_run (id, destination, state, started_at) \
         VALUES ('00000000-0000-7000-8000-000000000001', 'drive', 'running', 0)",
        [],
    )
    .expect("running");
    let reopened = BackupCenter::new(BackupParts {
        data: world.data.clone(),
        database: world.database.clone(),
        clock: world.clock.clone(),
        ids: world.ids.clone(),
        journal: world.journal.clone(),
        google: GoogleSetup {
            endpoints: Endpoints::loopback(world.google.port()),
            secrets: world.secrets.clone(),
            browser: Arc::new(FakeBrowser(world.google.clone())),
            wait: Arc::new(|_| Arc::new(NoWait)),
        },
    });
    let running: i64 = raw
        .query_row("SELECT count(*) FROM backup_run WHERE state = 'running'", [], |row| {
            row.get(0)
        })
        .expect("count");
    assert_eq!(running, 0);
    assert_eq!(reopened.overview().last_drive, None);
}

#[test]
fn restaurar_um_backup_do_drive() {
    let world = World::new();
    let ml = world.study("ML");
    world.note(ml, "Gradiente", "antes");
    world.connect();
    succeeded(&world.back_up(Place::Drive));
    world.note(ml, "Depois", "x");
    world.center.list(Place::Drive);
    let id = world.settled().listing.expect("listing").backups[0].id.clone();
    world.center.prepare(Place::Drive, &id);
    assert!(world.settled().ready.is_some());

    world.center.restore().expect("restore");

    assert_eq!(world.titles(), ["Gradiente"]);
    assert_eq!(world.center.overview().cloud, Cloud::Reconnect);
}
