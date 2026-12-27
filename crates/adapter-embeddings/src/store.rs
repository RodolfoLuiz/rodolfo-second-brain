use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use sha1::Sha1;
use sha2::Sha256;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::{Digest, ModelFile, ModelSpec};

pub const HUB: &str = "https://huggingface.co";

const CHUNK: u64 = 8 << 20;
const BUFFER: usize = 16 << 10;
const MARKER: &str = "verified";
const CONNECT: Duration = Duration::from_secs(15);
// Time without a single byte; a slow connection that keeps sending is never cut by it.
const IDLE: Duration = Duration::from_secs(30);
const TICK: Duration = Duration::from_millis(100);
// Bounds one chunk, and ends a thread left waiting on a connection that was given up.
const REQUEST: Duration = Duration::from_secs(1800);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DownloadError {
    #[error("sem conexão: o que já foi baixado fica guardado para continuar")]
    Offline,
    #[error("download cancelado")]
    Cancelled,
    #[error("não há espaço suficiente no disco")]
    NoSpace,
    #[error("o arquivo {0} não passou na verificação e foi descartado")]
    Corrupt(String),
    #[error("o servidor respondeu com o código {0}")]
    Server(u16),
    #[error("falha ao gravar o modelo ({0:?})")]
    Io(io::ErrorKind),
}

impl From<io::Error> for DownloadError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull => Self::NoSpace,
            kind => Self::Io(kind),
        }
    }
}

pub trait Disk: Send + Sync {
    fn reserve(&self, folder: &Path, bytes: u64) -> io::Result<()>;
}

pub struct SystemDisk;

impl Disk for SystemDisk {
    // NTFS allocates the whole length at once, so this fails when the download would not fit.
    fn reserve(&self, folder: &Path, bytes: u64) -> io::Result<()> {
        let probe = folder.join("space.probe");
        let reserved = File::create(&probe).and_then(|file| file.set_len(bytes));
        fs::remove_file(&probe)?;
        reserved
    }
}

pub struct ModelStore {
    folder: PathBuf,
    spec: ModelSpec,
    origin: String,
    disk: Arc<dyn Disk>,
    agent: Agent,
    chunk: u64,
    idle: Duration,
}

impl ModelStore {
    pub fn new(root: PathBuf, spec: ModelSpec, origin: &str, disk: Arc<dyn Disk>) -> Self {
        let secure = origin.starts_with("https:");
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .https_only(secure)
            .proxy(secure.then(ureq::Proxy::try_from_env).flatten())
            .http_status_as_error(false)
            .timeout_connect(Some(CONNECT))
            .timeout_global(Some(REQUEST))
            .build();
        let name = spec.repository.replace('/', "--");
        let revision: String = spec.revision.chars().take(8).collect();
        Self {
            folder: root.join(format!("{name}-{revision}")),
            spec,
            origin: origin.trim_end_matches('/').to_owned(),
            disk,
            agent: config.new_agent(),
            chunk: CHUNK,
            idle: IDLE,
        }
    }

    #[must_use]
    pub fn with_chunk(mut self, bytes: u64) -> Self {
        self.chunk = bytes.max(1);
        self
    }

    #[must_use]
    pub fn with_idle(mut self, limit: Duration) -> Self {
        self.idle = limit;
        self
    }

    pub fn spec(&self) -> &ModelSpec {
        &self.spec
    }

    pub fn source(&self) -> String {
        format!("{}/{}", self.origin, self.spec.repository)
    }

    pub fn path(&self, file: &str) -> PathBuf {
        self.folder.join(file)
    }

    pub fn partial(&self, file: &str) -> PathBuf {
        self.folder.join(format!("{file}.part"))
    }

    // Cheap on purpose: the digests were checked before the marker was written.
    pub fn installed(&self) -> bool {
        let marked = fs::read_to_string(self.path(MARKER)).is_ok_and(|found| found == self.spec.revision);
        marked
            && self
                .spec
                .files()
                .all(|file| length(&self.path(&file.path)) == Some(file.size))
    }

    pub fn verify(&self) -> Result<(), DownloadError> {
        for file in self.spec.files() {
            let path = self.path(&file.path);
            if !matches(&path, file)? {
                discard(&self.path(MARKER))?;
                discard(&path)?;
                return Err(DownloadError::Corrupt(file.path.clone()));
            }
        }
        Ok(())
    }

    pub fn remove(&self) -> Result<(), DownloadError> {
        match fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    pub fn download(&self, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<(), DownloadError> {
        let total = self.spec.size();
        if self.installed() {
            progress(total, total);
            return Ok(());
        }
        fs::create_dir_all(&self.folder)?;
        discard(&self.path(MARKER))?;
        let held: u64 = self
            .spec
            .files()
            .map(|file| {
                let found = length(&self.path(&file.path)).or_else(|| length(&self.partial(&file.path)));
                found.unwrap_or_default().min(file.size)
            })
            .sum();
        self.disk
            .reserve(&self.folder, total - held)
            .map_err(|_| DownloadError::NoSpace)?;
        let mut done = 0;
        for file in self.spec.files() {
            let path = self.path(&file.path);
            if !matches(&path, file)? {
                self.fetch(file, cancel, &mut |have| progress(done + have, total))?;
                let partial = self.partial(&file.path);
                if !matches(&partial, file)? {
                    discard(&partial)?;
                    return Err(DownloadError::Corrupt(file.path.clone()));
                }
                fs::rename(&partial, &path)?;
            }
            done += file.size;
            progress(done, total);
        }
        fs::write(self.path(MARKER), &self.spec.revision)?;
        Ok(())
    }

    fn fetch(&self, file: &ModelFile, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<(), DownloadError> {
        let partial = self.partial(&file.path);
        if let Some(folder) = partial.parent() {
            fs::create_dir_all(folder)?;
        }
        let url = format!(
            "{}/{}/resolve/{}/{}",
            self.origin, self.spec.repository, self.spec.revision, file.path
        );
        // Not in append mode: Windows refuses to truncate such a handle.
        let mut out = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&partial)?;
        let mut have = out.seek(SeekFrom::End(0))?;
        if have > file.size {
            out.set_len(0)?;
            have = out.seek(SeekFrom::Start(0))?;
        }
        while have < file.size {
            if cancel.load(Ordering::SeqCst) {
                return Err(DownloadError::Cancelled);
            }
            let mut end = have.saturating_add(self.chunk).min(file.size);
            let replies = self.request(&url, format!("bytes={have}-{}", end - 1));
            let Piece::Head { status, range } = self.receive(&replies, cancel)? else {
                return Err(DownloadError::Offline);
            };
            match status {
                206 if range.starts_with(&format!("bytes {have}-")) => {}
                200 => {
                    out.set_len(0)?;
                    (have, end) = (out.seek(SeekFrom::Start(0))?, file.size);
                }
                status => return Err(DownloadError::Server(status)),
            }
            while have < end {
                let Piece::Data(bytes) = self.receive(&replies, cancel)? else {
                    return Err(DownloadError::Offline);
                };
                let kept = usize::try_from(end - have).map_or(bytes.len(), |left| left.min(bytes.len()));
                out.write_all(&bytes[..kept])?;
                have += kept as u64;
                progress(have);
            }
        }
        Ok(())
    }
}

enum Piece {
    Head { status: u16, range: String },
    Data(Vec<u8>),
}

impl ModelStore {
    // A read cannot be interrupted, so it happens aside and the download only waits for it.
    fn request(&self, url: &str, range: String) -> Receiver<Piece> {
        let (sent, replies) = mpsc::sync_channel(4);
        let request = self.agent.get(url).header("Range", range);
        std::thread::spawn(move || {
            let Ok(response) = request.call() else { return };
            let span = response.headers().get("content-range");
            let head = Piece::Head {
                status: response.status().as_u16(),
                range: span
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or_default()
                    .to_owned(),
            };
            let mut body = response.into_body().into_reader();
            let mut buffer = [0; BUFFER];
            if sent.send(head).is_err() {
                return;
            }
            while let Ok(read @ 1..) = body.read(&mut buffer) {
                if sent.send(Piece::Data(buffer[..read].to_vec())).is_err() {
                    return;
                }
            }
        });
        replies
    }

    // The end of the reply, clean or not, is `Offline`: the caller stops asking once it has enough.
    fn receive(&self, replies: &Receiver<Piece>, cancel: &AtomicBool) -> Result<Piece, DownloadError> {
        let waiting = Instant::now();
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(DownloadError::Cancelled);
            }
            match replies.recv_timeout(TICK.min(self.idle)) {
                Ok(piece) => return Ok(piece),
                Err(RecvTimeoutError::Timeout) if waiting.elapsed() < self.idle => {}
                Err(_) => return Err(DownloadError::Offline),
            }
        }
    }
}

fn length(path: &Path) -> Option<u64> {
    fs::metadata(path)
        .ok()
        .filter(fs::Metadata::is_file)
        .map(|found| found.len())
}

fn discard(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn matches(path: &Path, file: &ModelFile) -> io::Result<bool> {
    if length(path) != Some(file.size) {
        return Ok(false);
    }
    let found = match &file.digest {
        Digest::Sha256(expected) => (expected, digest::<Sha256>(path, "")?),
        Digest::GitBlob(expected) => (expected, digest::<Sha1>(path, &format!("blob {}\0", file.size))?),
    };
    Ok(found.0.eq_ignore_ascii_case(&found.1))
}

fn digest<H: Hashing>(path: &Path, header: &str) -> io::Result<String> {
    let mut hasher = H::default();
    hasher.feed(header.as_bytes());
    let mut file = File::open(path)?;
    let mut buffer = [0; BUFFER];
    loop {
        match file.read(&mut buffer)? {
            0 => break,
            read => hasher.feed(&buffer[..read]),
        }
    }
    Ok(hasher.hex())
}

// sha1 and sha2 are on different versions of the digest traits.
trait Hashing: Default {
    fn feed(&mut self, bytes: &[u8]);
    fn hex(self) -> String;
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Hashing for Sha256 {
    fn feed(&mut self, bytes: &[u8]) {
        sha2::Digest::update(self, bytes);
    }

    fn hex(self) -> String {
        hex(&sha2::Digest::finalize(self))
    }
}

impl Hashing for Sha1 {
    fn feed(&mut self, bytes: &[u8]) {
        sha1::Digest::update(self, bytes);
    }

    fn hex(self) -> String {
        hex(&sha1::Digest::finalize(self))
    }
}
