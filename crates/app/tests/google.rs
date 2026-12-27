#![cfg(test)]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use adapter_google::{Browser, BrowserFailed, Cancellation, DriveStore, Endpoints, Feature, GoogleAuth, ThreadWait};
use adapter_sqlite::SqliteSnapshots;
use adapter_system::{DataRoot, FolderStore, FsBlobStore, SystemClock, UuidV7Generator};
use app::open_data;
use backup::{BackupStore, Backups, Ports};
use kernel::{BlobStore, Secret, SecretStore};
use rusqlite::Connection;
use testkit::{FakeGoogle, InMemorySecretStore};

struct FakeBrowser(Arc<FakeGoogle>);

impl Browser for FakeBrowser {
    fn open(&self, url: &str) -> Result<(), BrowserFailed> {
        let redirect = self.0.authorize(url);
        thread::spawn(move || {
            let (authority, path) = redirect
                .trim_start_matches("http://")
                .split_once('/')
                .expect("redirect");
            let mut stream = TcpStream::connect(authority).expect("connect");
            write!(stream, "GET /{path} HTTP/1.1\r\nHost: {authority}\r\n\r\n").expect("write");
            let _ = stream.read_to_end(&mut Vec::new());
        });
        Ok(())
    }
}

struct Capture(Mutex<String>);

impl log::Log for Capture {
    fn enabled(&self, _metadata: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let mut lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        lines.push_str(&record.args().to_string());
    }

    fn flush(&self) {}
}

static LOG: Capture = Capture(Mutex::new(String::new()));

fn files(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root).expect("dir") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push(path);
        }
    }
    found
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|window| window == text.as_bytes())
}

#[test]
fn inspecionar_os_arquivos_do_app() {
    log::set_logger(&LOG).expect("logger");
    log::set_max_level(log::LevelFilter::Trace);
    let dir = tempfile::tempdir().expect("tempdir");
    let root = DataRoot::new(dir.path().join("app"));
    let chosen = dir.path().join("escolhida");
    fs::create_dir(&chosen).expect("folder");
    let database = open_data(&root).expect("open");
    let blobs = FsBlobStore::new(root.blobs());
    let image = blobs.put(b"imagem sintetica").expect("blob");

    let google = Arc::new(FakeGoogle::start());
    let secrets = Arc::new(InMemorySecretStore::default());
    let clock = Arc::new(SystemClock);
    let auth = GoogleAuth::new(
        Endpoints::loopback(google.port()),
        "cliente-de-teste".to_owned(),
        secrets.clone(),
        clock.clone(),
    );
    auth.set_client_secret(Some(&Secret::new("segredo-sentinela".to_owned())))
        .expect("vault");
    let browser = FakeBrowser(google.clone());
    for feature in [Feature::Backup, Feature::Calendar] {
        auth.connect(feature, &browser, &Cancellation::default(), Duration::from_secs(20))
            .expect("connect");
    }
    let connection = Connection::open(root.database()).expect("connection");
    connection
        .execute_batch(&format!(
            "INSERT INTO setting VALUES ('marcador', 'controle-presente');
             INSERT INTO book VALUES ('{image}', 8, 'Um', '', NULL, NULL, NULL);"
        ))
        .expect("content");

    let source = SqliteSnapshots::new(root.database(), root.scratch());
    let drive = DriveStore::new(auth.clone(), clock.clone(), Arc::new(ThreadWait::default()));
    let folder = FolderStore::new(chosen.clone());
    let log = database.backup_log();
    let ids = UuidV7Generator::new(clock.clone());
    for store in [&drive as &dyn BackupStore, &folder] {
        let ports = Ports {
            source: &source,
            blobs: &blobs,
            store,
            log: &log,
            clock: &*clock,
            ids: &ids,
        };
        Backups::new(ports, "0.1.0").run(&|| false).expect("backup");
    }

    let mut secret_values = google.issued_tokens();
    secret_values.push("segredo-sentinela".to_owned());
    secret_values.push("codigo-sentinela".to_owned());
    assert!(secret_values.len() >= 6);
    for key in ["google.backup.refresh_token", "google.calendar.refresh_token"] {
        let stored = secrets.get(key).expect("vault").expect("connected");
        assert!(secret_values.iter().any(|value| value == stored.expose()));
    }
    let mut inspected: Vec<Vec<u8>> = files(dir.path())
        .into_iter()
        .map(|path| fs::read(path).expect("bytes"))
        .collect();
    inspected.extend(google.files().into_iter().map(|file| file.content));
    inspected.push(
        LOG.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .into_bytes(),
    );

    assert!(inspected.iter().any(|bytes| holds(bytes, "controle-presente")));
    for value in &secret_values {
        assert!(!inspected.iter().any(|bytes| holds(bytes, value)), "{value}");
    }
}
