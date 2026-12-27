use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use std::{fs, path::PathBuf};

use adapter_google::{AuthError, Browser, Cancellation, DriveStore, Endpoints, Feature, GoogleAuth, Status, Wait};
use adapter_sqlite::{Database, Owner, SqliteDatabaseCheck, SqliteSettings, SqliteSnapshots, contents};
use adapter_system::{DataRoot, FolderStore, FsBlobStore};
use backup::{
    AreaError, BackupError, BackupId, BackupLog, BackupStore, Backups, BlobProblem, CheckError, Destination, Ports,
    Prepared, RestoreError, Restorer, SnapshotError, State, StoreError, catalog, is_due,
};
use driving_desktop::backup_host::{
    BackupHost, Cloud, Listing, Overview, Place, Previous, Ready, Report, StoredBackup,
};
use driving_desktop::journal::{Journal, Subject};
use driving_desktop::wording::sentence;
use kernel::{Clock, IdGenerator, Secret, SecretStore, SettingStore, Sha256};
use time::OffsetDateTime;

const FOLDER: &str = "backup.folder";
const CLIENT_ID: &str = "google.client_id";
const NOTICE: &str = "backup.notice";
const DAILY_CHECK: Duration = Duration::from_secs(30);
pub(crate) const APPROVAL: Duration = Duration::from_secs(300);
const CLOSING: Duration = Duration::from_secs(5);
const FIRST_RETRY: time::Duration = time::Duration::minutes(5);
const LAST_RETRY: time::Duration = time::Duration::hours(4);
const NO_CLIENT: &str = "Configure o seu cliente OAuth antes: informe o client ID e o client secret (o passo a passo \
                         está em docs/google.md).";
const BUSY: &str = "Já há uma operação de backup em andamento; espere terminar.";

pub type Waits = Arc<dyn Fn(Cancellation) -> Arc<dyn Wait> + Send + Sync>;

#[derive(Clone)]
pub struct GoogleSetup {
    pub endpoints: Endpoints,
    pub secrets: Arc<dyn SecretStore>,
    pub browser: Arc<dyn Browser + Send + Sync>,
    pub wait: Waits,
}

pub struct BackupParts {
    pub data: DataRoot,
    pub database: Database,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGenerator>,
    pub journal: Arc<dyn Journal>,
    pub google: GoogleSetup,
}

#[derive(Default)]
struct Memory {
    working: Option<String>,
    cancellable: bool,
    cancel: Cancellation,
    report: Option<Report>,
    listing: Option<Listing>,
    ready: Option<(Ready, Prepared)>,
    cloud: Option<Cloud>,
    auth: Option<(String, GoogleAuth)>,
    daily_failure: Option<String>,
    failures: u32,
    retry_at: Option<OffsetDateTime>,
}

struct Inner {
    parts: BackupParts,
    memory: Mutex<Memory>,
    closing: AtomicBool,
    scheduled: AtomicBool,
}

#[derive(Clone)]
pub struct BackupCenter {
    inner: Arc<Inner>,
}

fn good(text: impl Into<String>) -> Option<Report> {
    Some(Report {
        text: text.into(),
        failure: false,
    })
}

fn bad(text: impl Into<String>) -> Option<Report> {
    Some(Report {
        text: text.into(),
        failure: true,
    })
}

impl BackupCenter {
    // Only the app builds it, after the single instance is certain: nothing else can be running a backup.
    pub fn new(parts: BackupParts) -> Self {
        let log = parts.database.backup_log();
        for destination in [Destination::Folder, Destination::Drive] {
            if log.interrupt_running(destination, parts.clock.now_utc()).is_err() {
                parts.journal.record("backup.interrupted", Subject::App, "storage");
            }
        }
        Self {
            inner: Arc::new(Inner {
                parts,
                memory: Mutex::default(),
                closing: AtomicBool::new(false),
                scheduled: AtomicBool::new(false),
            }),
        }
    }

    // One step of the daily schedule, on the calling thread.
    pub fn tick(&self) {
        if self.inner.closing.load(Ordering::SeqCst) || self.cloud() != Cloud::Connected {
            return;
        }
        let parts = &self.inner.parts;
        let now = parts.clock.now_utc();
        let Ok(last) = parts.database.backup_log().last_completed(Destination::Drive) else {
            return;
        };
        if !is_due(last, parts.clock.as_ref()) || self.memory().retry_at.is_some_and(|at| now < at) {
            return;
        }
        let Some(cancel) = self.begin("Enviando o backup do dia ao Drive…", true) else {
            return;
        };
        let outcome = self.run_backup(Place::Drive, &cancel);
        let mut memory = self.memory();
        if let Err(message) = outcome {
            memory.failures += 1;
            let pause = FIRST_RETRY * 2_i32.saturating_pow(memory.failures.min(12) - 1);
            memory.retry_at = Some(now + pause.min(LAST_RETRY));
            memory.daily_failure = Some(message);
        }
        finish(&mut memory);
    }

    pub fn start_every(&self, interval: Duration) {
        if self.inner.scheduled.swap(true, Ordering::SeqCst) {
            return;
        }
        let center = self.clone();
        thread::spawn(move || {
            let mut waited = Duration::ZERO;
            while !center.inner.closing.load(Ordering::SeqCst) {
                let slice = interval.min(Duration::from_millis(200));
                thread::sleep(slice);
                waited += slice;
                if waited >= interval {
                    waited = Duration::ZERO;
                    center.tick();
                }
            }
        });
    }

    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.inner.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn record(&self, operation: &'static str, outcome: &'static str) {
        self.inner.parts.journal.record(operation, Subject::App, outcome);
    }

    fn begin(&self, label: &str, cancellable: bool) -> Option<Cancellation> {
        let mut memory = self.memory();
        if memory.working.is_some() {
            return None;
        }
        memory.working = Some(label.to_owned());
        memory.cancellable = cancellable;
        memory.cancel = Cancellation::default();
        Some(memory.cancel.clone())
    }

    fn spawn(
        &self,
        label: &str,
        cancellable: bool,
        job: impl FnOnce(&Self, &Cancellation) -> Option<Report> + Send + 'static,
    ) {
        let Some(cancel) = self.begin(label, cancellable) else {
            self.memory().report = bad(BUSY);
            return;
        };
        self.memory().report = None;
        let center = self.clone();
        thread::spawn(move || {
            let report = job(&center, &cancel);
            let mut memory = center.memory();
            memory.report = report;
            finish(&mut memory);
        });
    }

    fn settings(&self) -> SqliteSettings {
        SqliteSettings::new(self.inner.parts.database.clone())
    }

    fn setting(&self, key: &str) -> String {
        self.settings().get(key).ok().flatten().unwrap_or_default()
    }

    fn save(&self, key: &str, value: &str) -> bool {
        let saved = self.settings().set(key, value).is_ok();
        if !saved {
            self.record("settings.save", "storage");
        }
        saved
    }

    fn auth_for(&self, client_id: String) -> GoogleAuth {
        let parts = &self.inner.parts;
        let google = &parts.google;
        GoogleAuth::new(
            google.endpoints.clone(),
            client_id,
            google.secrets.clone(),
            parts.clock.clone(),
        )
    }

    // Kept while the client is the same: it serialises the renewal of tokens.
    pub(crate) fn auth(&self) -> Result<GoogleAuth, String> {
        let client_id = self.setting(CLIENT_ID);
        if client_id.is_empty() {
            return Err(NO_CLIENT.to_owned());
        }
        let known = self.memory().auth.clone();
        let auth = match known {
            Some((id, auth)) if id == client_id => auth,
            _ => {
                let auth = self.auth_for(client_id.clone());
                self.memory().auth = Some((client_id, auth.clone()));
                auth
            }
        };
        match auth.has_client_secret() {
            Ok(true) => Ok(auth),
            Ok(false) => Err(NO_CLIENT.to_owned()),
            Err(error) => Err(sentence(&error.to_string())),
        }
    }

    pub(crate) fn google(&self) -> &GoogleSetup {
        &self.inner.parts.google
    }

    pub(crate) fn connection(&self, feature: Feature) -> Cloud {
        let client_id = self.setting(CLIENT_ID);
        if client_id.is_empty() {
            return Cloud::NoClient;
        }
        let auth = self.auth_for(client_id);
        match (auth.has_client_secret(), auth.status(feature)) {
            (Ok(false), _) => Cloud::NoClient,
            (Ok(true), Ok(Status::Connected)) => Cloud::Connected,
            (Ok(true), Ok(Status::Disconnected)) => Cloud::Disconnected,
            (Ok(true), Ok(Status::ReconnectRequired)) => Cloud::Reconnect,
            _ => Cloud::VaultFailed,
        }
    }

    fn cloud(&self) -> Cloud {
        if let Some(cloud) = self.memory().cloud {
            return cloud;
        }
        let cloud = self.connection(Feature::Backup);
        self.memory().cloud = Some(cloud);
        cloud
    }

    fn chosen_folder(&self) -> Result<PathBuf, String> {
        let text = self.setting(FOLDER);
        let chosen = PathBuf::from(text.trim());
        if text.trim().is_empty() {
            return Err("Escolha a pasta do backup.".to_owned());
        }
        if !chosen.is_absolute() {
            return Err("Informe o caminho completo da pasta do backup.".to_owned());
        }
        let unavailable = "A pasta do backup não existe ou não está disponível.";
        let real = fs::canonicalize(&chosen).map_err(|_| unavailable.to_owned())?;
        let data = self.inner.parts.data.data();
        let root = data.parent().and_then(|root| fs::canonicalize(root).ok());
        let root = root.ok_or("Não foi possível conferir a pasta de dados do app.")?;
        if real.starts_with(root) {
            return Err(
                "A pasta escolhida fica dentro da pasta de dados do app. Escolha outra: o backup precisa sobreviver \
                 a ela."
                    .to_owned(),
            );
        }
        Ok(chosen)
    }

    fn store(&self, place: Place, cancel: &Cancellation) -> Result<Box<dyn BackupStore>, String> {
        match place {
            Place::Folder => Ok(Box::new(FolderStore::new(self.chosen_folder()?))),
            Place::Drive => {
                let auth = self.auth()?;
                match auth.status(Feature::Backup) {
                    Ok(Status::Connected) => {}
                    Ok(_) => return Err("Conecte a conta do Google antes.".to_owned()),
                    Err(error) => return Err(sentence(&error.to_string())),
                }
                let parts = &self.inner.parts;
                let wait = (parts.google.wait)(cancel.clone());
                let store = DriveStore::new(auth, parts.clock.clone(), wait);
                Ok(Box::new(store.with_cancellation(cancel.clone())))
            }
        }
    }

    fn run_backup(&self, place: Place, cancel: &Cancellation) -> Result<Report, String> {
        let store = self.store(place, cancel)?;
        let parts = &self.inner.parts;
        let source = SqliteSnapshots::new(parts.data.database(), parts.data.scratch());
        let ports = Ports {
            source: &source,
            blobs: &FsBlobStore::new(parts.data.blobs()),
            store: store.as_ref(),
            log: &parts.database.backup_log(),
            clock: parts.clock.as_ref(),
            ids: parts.ids.as_ref(),
        };
        let outcome = Backups::new(ports, env!("CARGO_PKG_VERSION")).run(&|| cancel.is_cancelled());
        match outcome {
            Ok(completed) => {
                self.record("backup.run", "ok");
                if place == Place::Drive {
                    let mut memory = self.memory();
                    (memory.failures, memory.retry_at, memory.daily_failure) = (0, None, None);
                }
                let mut text = format!("Backup concluído em {}.", self.when(completed.created_at));
                if completed.cleanup_error.is_some() {
                    text.push_str(" Não foi possível remover os backups antigos agora.");
                }
                Ok(Report { text, failure: false })
            }
            Err(error) => {
                self.record("backup.run", code(&error));
                Err(self.explain(&error))
            }
        }
    }

    fn explain(&self, error: &BackupError) -> String {
        match error {
            BackupError::Blobs(problems) => format!(
                "O backup não foi concluído. Afetados: {}.",
                self.affected(problems).join("; ")
            ),
            BackupError::Store(StoreError::Full) => {
                "O backup não foi concluído: o destino do backup está sem espaço. Nenhum backup anterior foi apagado."
                    .to_owned()
            }
            BackupError::Store(StoreError::Busy) => {
                "O backup não começou: outro backup está usando este destino. Se uma tentativa foi interrompida, o \
                 bloqueio expira em até 1 hora."
                    .to_owned()
            }
            other => {
                let cause = match other {
                    BackupError::Snapshot(SnapshotError::Failed(_)) => "não foi possível copiar o banco".to_owned(),
                    BackupError::Local(_) => "não foi possível ler os arquivos locais".to_owned(),
                    BackupError::Log(_) => "não foi possível registrar o backup".to_owned(),
                    BackupError::Store(StoreError::Failed(_)) => "o destino do backup respondeu com um erro".to_owned(),
                    other => other.to_string(),
                };
                format!("O backup não foi concluído: {}.", cause.trim_end_matches('.'))
            }
        }
    }

    fn affected(&self, problems: &[BlobProblem]) -> Vec<String> {
        let found: Vec<(Sha256, &str)> = problems
            .iter()
            .map(|problem| match problem {
                BlobProblem::Missing(hash) => (*hash, "arquivo ausente"),
                BlobProblem::Corrupt(hash) => (*hash, "arquivo corrompido"),
            })
            .collect();
        let hashes: Vec<Sha256> = found.iter().map(|(hash, _)| *hash).collect();
        let owners = self.inner.parts.database.blob_owners(&hashes).unwrap_or_default();
        found
            .iter()
            .flat_map(|(hash, problem)| {
                let mut names: Vec<String> = owners
                    .iter()
                    .filter(|(owned, _)| owned == hash)
                    .map(|(_, owner)| match owner {
                        Owner::Book(title) => format!("o livro “{title}” ({problem})"),
                        Owner::Cover(title) => format!("a capa do livro “{title}” ({problem})"),
                        Owner::Note(title) => format!("uma imagem da nota “{title}” ({problem})"),
                        Owner::Card { study, summary } => {
                            format!("uma imagem do card “{summary}” do estudo “{study}” ({problem})")
                        }
                        Owner::Draft { study, summary } => {
                            format!("uma imagem do rascunho “{summary}” do estudo “{study}” ({problem})")
                        }
                    })
                    .collect();
                if names.is_empty() {
                    names.push(format!("um arquivo sem nome conhecido ({problem})"));
                }
                names
            })
            .collect()
    }

    fn when(&self, at: OffsetDateTime) -> String {
        let at = at.to_offset(self.inner.parts.clock.local_offset(at));
        format!(
            "{:02}/{:02}/{} {:02}:{:02}",
            at.day(),
            u8::from(at.month()),
            at.year(),
            at.hour(),
            at.minute()
        )
    }

    fn listed(&self, place: Place, cancel: &Cancellation) -> Result<Listing, String> {
        let store = self.store(place, cancel)?;
        let entries = catalog(store.as_ref()).map_err(|error| sentence(&error.to_string()))?;
        let backups = entries
            .into_iter()
            .map(|entry| {
                let manifest = entry.state.manifest();
                StoredBackup {
                    id: entry.id.to_string(),
                    when: manifest.map_or("data desconhecida".to_owned(), |found| self.when(found.created_at)),
                    size: manifest.map_or(String::new(), |found| {
                        let blobs: u64 = found.blobs.iter().map(|blob| blob.size).sum();
                        size(found.database.size + blobs)
                    }),
                    complete: matches!(entry.state, State::Complete(_)),
                }
            })
            .collect();
        Ok(Listing { place, backups })
    }

    fn prepared(&self, place: Place, id: &str, cancel: &Cancellation) -> Result<(Ready, Prepared), String> {
        let store = self.store(place, cancel)?;
        let id: BackupId = id.parse().map_err(|_| "Backup desconhecido.".to_owned())?;
        let parts = &self.inner.parts;
        let restorer = Restorer {
            store: store.as_ref(),
            area: &parts.data,
            database: &SqliteDatabaseCheck,
            ids: parts.ids.as_ref(),
        };
        let prepared = restorer.prepare(id).map_err(|error| {
            self.record("backup.verify", "refused");
            restore_message(&error)
        })?;
        let found = contents(prepared.database()).map_err(|_| "Não foi possível ler o backup.".to_owned())?;
        let manifest = &prepared.manifest;
        let blobs: u64 = manifest.blobs.iter().map(|blob| blob.size).sum();
        let ready = Ready {
            when: self.when(manifest.created_at),
            size: size(manifest.database.size + blobs),
            contents: [
                count(found.spaces, "estudo ou projeto", "estudos e projetos"),
                count(found.notes, "nota", "notas"),
                count(found.books, "livro", "livros"),
                count(found.annotations, "marcação", "marcações"),
                count(found.cards, "card", "cards"),
                count(found.reviews, "revisão", "revisões"),
            ]
            .join(", "),
        };
        Ok((ready, prepared))
    }

    // Runs the exchange of the data folder with the database closed, and opens whatever ended up in place.
    fn exchange(&self, run: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let parts = &self.inner.parts;
        parts
            .database
            .close()
            .map_err(|_| "Não foi possível fechar o banco; nada foi alterado.".to_owned())?;
        let outcome = run();
        if parts.database.reopen(&parts.data.database()).is_err() {
            self.record("database.open", "after_restore");
            return Err("Não foi possível reabrir os dados. Feche o app e abra de novo.".to_owned());
        }
        outcome
    }

    fn created_at(&self, id: BackupId) -> String {
        let hex: String = id
            .to_string()
            .chars()
            .filter(char::is_ascii_hexdigit)
            .take(12)
            .collect();
        let millis = i128::from(u64::from_str_radix(&hex, 16).unwrap_or_default());
        OffsetDateTime::from_unix_timestamp_nanos(millis * 1_000_000)
            .map_or_else(|_| "data desconhecida".to_owned(), |at| self.when(at))
    }
}

fn finish(memory: &mut Memory) {
    memory.working = None;
    memory.cancellable = false;
    memory.cloud = None;
}

fn code(error: &BackupError) -> &'static str {
    match error {
        BackupError::Store(StoreError::Full) => "full",
        BackupError::Store(StoreError::Busy) => "busy",
        BackupError::Store(StoreError::Disconnected) => "disconnected",
        BackupError::Store(_) => "destination",
        BackupError::Snapshot(_) => "snapshot",
        BackupError::Blobs(_) | BackupError::Local(_) => "files",
        BackupError::Verification => "verification",
        BackupError::Cancelled => "cancelled",
        BackupError::Log(_) => "log",
    }
}

// The causes that carry text from the system or a library stay out of the screen.
fn restore_message(error: &RestoreError) -> String {
    match error {
        RestoreError::Area(AreaError::Failed(_)) => "Não foi possível manipular os dados locais.".to_owned(),
        RestoreError::Check(CheckError::Failed(_)) => "Não foi possível preparar o banco do backup.".to_owned(),
        RestoreError::Store(StoreError::Failed(_)) => "O destino do backup respondeu com um erro.".to_owned(),
        other => sentence(&other.to_string()),
    }
}

fn size(bytes: u64) -> String {
    const MB: u64 = 1 << 20;
    if bytes < MB {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{},{} MB", bytes / MB, bytes % MB * 10 / MB)
    }
}

fn count(total: u64, one: &str, many: &str) -> String {
    format!("{total} {}", if total == 1 { one } else { many })
}

fn connection_failure(error: AuthError) -> Option<Report> {
    bad(sentence(&error.to_string()))
}

impl BackupHost for BackupCenter {
    fn overview(&self) -> Overview {
        let parts = &self.inner.parts;
        // Read first: a job that ends meanwhile must not be reported with what was true before it.
        let working = self.memory().working.clone();
        let cloud = self.cloud();
        let log = parts.database.backup_log();
        let last = |destination| {
            let found = log.last_completed(destination).ok().flatten();
            found.map(|at| self.when(at))
        };
        let previous = parts.data.previous().unwrap_or_default();
        let previous = previous.into_iter().map(|id| Previous {
            id: id.to_string(),
            when: self.created_at(id),
        });
        let (folder, client_id) = (self.setting(FOLDER), self.setting(CLIENT_ID));
        let (last_folder, last_drive) = (last(Destination::Folder), last(Destination::Drive));
        let previous = previous.collect();
        let memory = self.memory();
        Overview {
            folder,
            client_id,
            cloud,
            last_folder,
            last_drive,
            daily_failure: memory.daily_failure.clone(),
            working,
            cancellable: memory.cancellable,
            report: memory.report.clone(),
            listing: memory.listing.clone(),
            ready: memory.ready.as_ref().map(|(ready, _)| ready.clone()),
            previous,
        }
    }

    fn set_folder(&self, folder: &str) {
        self.save(FOLDER, folder.trim());
        let mut memory = self.memory();
        if memory
            .listing
            .as_ref()
            .is_some_and(|listing| listing.place == Place::Folder)
        {
            memory.listing = None;
        }
    }

    fn back_up(&self, place: Place) {
        let label = match place {
            Place::Folder => "Fazendo o backup na pasta…",
            Place::Drive => "Enviando o backup ao Drive…",
        };
        self.spawn(label, true, move |center, cancel| {
            let outcome = center.run_backup(place, cancel);
            let shown = center
                .memory()
                .listing
                .as_ref()
                .is_some_and(|listing| listing.place == place);
            if shown && let Ok(listing) = center.listed(place, cancel) {
                center.memory().listing = Some(listing);
            }
            match outcome {
                Ok(report) => Some(report),
                Err(message) => bad(message),
            }
        });
    }

    fn list(&self, place: Place) {
        self.memory().listing = None;
        self.spawn("Lendo os backups…", false, move |center, cancel| {
            match center.listed(place, cancel) {
                Ok(listing) => {
                    center.memory().listing = Some(listing);
                    None
                }
                Err(message) => bad(message),
            }
        });
    }

    fn prepare(&self, place: Place, id: &str) {
        let id = id.to_owned();
        self.memory().ready = None;
        self.spawn("Conferindo o backup…", false, move |center, cancel| {
            match center.prepared(place, &id, cancel) {
                Ok(ready) => {
                    center.memory().ready = Some(ready);
                    None
                }
                Err(message) => bad(message),
            }
        });
    }

    fn discard(&self) {
        self.memory().ready = None;
    }

    fn save_client(&self, client_id: &str, client_secret: &str) {
        let (client_id, client_secret) = (client_id.trim(), client_secret.trim());
        let report = if client_id.is_empty() {
            bad("Informe o client ID.")
        } else {
            let auth = self.auth_for(client_id.to_owned());
            let secret = (!client_secret.is_empty()).then(|| Secret::new(client_secret.to_owned()));
            let stored = secret.map_or(Ok(()), |secret| auth.set_client_secret(Some(&secret)));
            match stored.and_then(|()| auth.has_client_secret()) {
                Err(error) => connection_failure(error),
                Ok(_) if !self.save(CLIENT_ID, client_id) => bad("Não foi possível salvar o client ID."),
                Ok(false) => bad("Informe o client secret."),
                Ok(true) => good("Cliente OAuth salvo. O segredo fica no cofre do Windows."),
            }
        };
        let mut memory = self.memory();
        memory.report = report;
        memory.cloud = None;
    }

    fn connect(&self) {
        let label = "Aguardando a sua aprovação no navegador…";
        self.spawn(label, true, |center, cancel| {
            let auth = match center.auth() {
                Ok(auth) => auth,
                Err(message) => return bad(message),
            };
            let browser = center.inner.parts.google.browser.clone();
            match auth.connect(Feature::Backup, browser.as_ref(), cancel, APPROVAL) {
                Ok(()) => {
                    center.record("google.connect", "ok");
                    let mut memory = center.memory();
                    (memory.failures, memory.retry_at, memory.daily_failure) = (0, None, None);
                    good("Google conectado.")
                }
                Err(error) => {
                    center.record("google.connect", "failed");
                    connection_failure(error)
                }
            }
        });
    }

    fn disconnect(&self) {
        self.spawn("Desconectando…", false, |center, _| {
            let auth = center.auth_for(center.setting(CLIENT_ID));
            let outcome = match auth.disconnect(Feature::Backup) {
                Ok(outcome) => outcome,
                Err(error) => return connection_failure(error),
            };
            {
                let mut memory = center.memory();
                memory.daily_failure = None;
                if memory
                    .listing
                    .as_ref()
                    .is_some_and(|listing| listing.place == Place::Drive)
                {
                    memory.listing = None;
                }
            }
            center.record("google.disconnect", if outcome.revoked { "ok" } else { "not_revoked" });
            let mut warnings = Vec::new();
            if !outcome.revoked {
                warnings.push(
                    "O Google não confirmou a revogação: remova o acesso do app na sua Conta do Google, em \
                     myaccount.google.com/connections.",
                );
            }
            if outcome.other_lost == Some(Feature::Calendar) {
                warnings.push("A agenda também perdeu o acesso: conecte-a de novo.");
            }
            if warnings.is_empty() {
                good("Google desconectado.")
            } else {
                bad(format!("Desconectado neste computador. {}", warnings.join(" ")))
            }
        });
    }

    fn cancel(&self) {
        self.memory().cancel.cancel();
    }

    fn restore(&self) -> Result<(), String> {
        if self.memory().ready.is_none() {
            return Err("Escolha um backup primeiro.".to_owned());
        }
        if self.begin("Restaurando…", false).is_none() {
            return Err(BUSY.to_owned());
        }
        let ready = self.memory().ready.take();
        let client_id = self.setting(CLIENT_ID);
        let outcome = self.exchange(|| {
            let (_, prepared) = ready.ok_or("Escolha um backup primeiro.")?;
            prepared.apply().map(drop).map_err(|error| restore_message(&error))
        });
        if outcome.is_ok() {
            self.record("backup.restore", "ok");
            if self.setting(CLIENT_ID).is_empty() && !client_id.is_empty() {
                self.save(CLIENT_ID, &client_id);
            }
            self.save(NOTICE, "restored");
            let auth = self.auth_for(String::new());
            for feature in [Feature::Backup, Feature::Calendar] {
                if auth.require_reconnect(feature).is_err() {
                    self.record("google.reconnect", "vault");
                }
            }
        } else {
            self.record("backup.restore", "failed");
        }
        let mut memory = self.memory();
        (memory.listing, memory.auth) = (None, None);
        finish(&mut memory);
        outcome
    }

    fn revert(&self, previous: &str) -> Result<(), String> {
        let previous: BackupId = previous.parse().map_err(|_| "Cópia desconhecida.".to_owned())?;
        if self.begin("Voltando aos dados anteriores…", false).is_none() {
            return Err(BUSY.to_owned());
        }
        let parts = &self.inner.parts;
        let keep_as = BackupId::from(parts.ids.next_id());
        let outcome = self.exchange(|| {
            let reverted = parts.data.revert(previous, keep_as);
            reverted.map(drop).map_err(|error| restore_message(&error.into()))
        });
        if outcome.is_ok() {
            self.record("backup.revert", "ok");
            self.save(NOTICE, "reverted");
        }
        finish(&mut self.memory());
        outcome
    }

    fn relaunch(&self) {
        let started = std::env::current_exe().and_then(|executable| {
            std::process::Command::new(executable)
                .args(std::env::args_os().skip(1))
                .env(crate::RELAUNCHED, "1")
                .spawn()
        });
        if started.is_err() {
            self.record("app.relaunch", "failed");
        }
    }

    fn start_daily(&self) {
        self.start_every(DAILY_CHECK);
    }

    fn shutdown(&self) {
        self.inner.closing.store(true, Ordering::SeqCst);
        self.cancel();
        let started = Instant::now();
        while self.memory().working.is_some() && started.elapsed() < CLOSING {
            thread::sleep(Duration::from_millis(20));
        }
        self.memory().ready = None;
    }

    fn take_notice(&self, model_installed: bool) -> Option<String> {
        let mut text = match self.setting(NOTICE).as_str() {
            "restored" => {
                "Backup restaurado. Reconecte o Google em Configurações > Backup e restauração, se você o usa. Os dados \
                 que estavam aqui foram guardados: para voltar atrás, use “Voltar aos dados anteriores” na mesma tela."
                    .to_owned()
            }
            "reverted" => "Os dados anteriores voltaram. Os que estavam em uso foram guardados.".to_owned(),
            _ => return None,
        };
        if !model_installed {
            text.push_str(
                " Baixe o modelo de busca em Configurações > Busca por significado, se quiser buscar por significado.",
            );
        }
        self.save(NOTICE, "");
        Some(text)
    }
}
