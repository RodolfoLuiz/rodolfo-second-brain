#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use adapter_google::{Browser, BrowserFailed, Cancellation, DriveStore, Endpoints, Feature, GoogleAuth, Wait};
use testkit::{FakeClock, FakeGoogle, InMemorySecretStore};
use time::macros::{datetime, offset};

pub const TIMEOUT: Duration = Duration::from_secs(20);
pub const CHUNK: usize = 256 * 1024;

pub fn send(url: &str, method: &str, host: Option<&str>) -> String {
    let rest = url.strip_prefix("http://").expect("loopback");
    let (authority, path) = rest.split_once('/').expect("path");
    let mut stream = TcpStream::connect(authority).expect("connect");
    let host = host.unwrap_or(authority);
    write!(stream, "{method} /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").expect("write");
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer
}

pub struct FakeBrowser {
    pub google: Arc<FakeGoogle>,
    pub opened: Mutex<Vec<String>>,
    pub pages: Arc<Mutex<Vec<String>>>,
    pub redirects: Arc<Mutex<Vec<String>>>,
}

impl FakeBrowser {
    pub fn new(google: Arc<FakeGoogle>) -> Self {
        Self {
            google,
            opened: Mutex::default(),
            pages: Arc::default(),
            redirects: Arc::default(),
        }
    }

    pub fn url(&self) -> String {
        self.opened.lock().unwrap_or_else(PoisonError::into_inner)[0].clone()
    }

    pub fn pages(&self) -> Vec<String> {
        for _ in 0..200 {
            let pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner).clone();
            if !pages.is_empty() {
                return pages;
            }
            thread::sleep(Duration::from_millis(5));
        }
        Vec::new()
    }
}

impl Browser for FakeBrowser {
    fn open(&self, url: &str) -> Result<(), BrowserFailed> {
        self.opened
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(url.to_owned());
        let redirect = self.google.authorize(url);
        self.redirects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(redirect.clone());
        let pages = self.pages.clone();
        thread::spawn(move || {
            let page = send(&redirect, "GET", None);
            pages.lock().unwrap_or_else(PoisonError::into_inner).push(page);
        });
        Ok(())
    }
}

pub struct RecordingWait {
    pub clock: Arc<FakeClock>,
    pub waits: Mutex<Vec<Duration>>,
    pub cancel: Mutex<Option<Cancellation>>,
}

impl RecordingWait {
    pub fn waits(&self) -> Vec<Duration> {
        self.waits.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Wait for RecordingWait {
    fn wait(&self, duration: Duration) {
        self.waits.lock().unwrap_or_else(PoisonError::into_inner).push(duration);
        self.clock.advance(duration.try_into().expect("duration"));
        if let Some(cancel) = self.cancel.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            cancel.cancel();
        }
    }
}

#[derive(Clone)]
pub struct World {
    pub google: Arc<FakeGoogle>,
    pub secrets: Arc<InMemorySecretStore>,
    pub clock: Arc<FakeClock>,
    pub wait: Arc<RecordingWait>,
    pub auth: GoogleAuth,
}

impl World {
    pub fn new() -> Self {
        let google = Arc::new(FakeGoogle::start());
        let secrets = Arc::new(InMemorySecretStore::default());
        let clock = Arc::new(FakeClock::new(datetime!(2026-12-26 12:00 UTC), offset!(-3)));
        let wait = Arc::new(RecordingWait {
            clock: clock.clone(),
            waits: Mutex::default(),
            cancel: Mutex::default(),
        });
        let auth = GoogleAuth::new(
            Endpoints::loopback(google.port()),
            "cliente-de-teste".to_owned(),
            secrets.clone(),
            clock.clone(),
        );
        Self {
            google,
            secrets,
            clock,
            wait,
            auth,
        }
    }

    pub fn connected() -> Self {
        let world = Self::new();
        world.connect(Feature::Backup);
        world
    }

    pub fn browser(&self) -> FakeBrowser {
        FakeBrowser::new(self.google.clone())
    }

    pub fn connect(&self, feature: Feature) {
        self.auth
            .connect(feature, &self.browser(), &Cancellation::default(), TIMEOUT)
            .expect("connect");
    }

    pub fn store(&self) -> DriveStore {
        DriveStore::new(self.auth.clone(), self.clock.clone(), self.wait.clone()).with_chunk_size(CHUNK)
    }
}
