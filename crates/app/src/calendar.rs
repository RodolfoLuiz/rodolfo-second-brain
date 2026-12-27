use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use adapter_google::{Cancellation, Feature, GoogleAuth, GoogleCalendar};
use classes::{
    CalendarError, CalendarSource, ClassError, ClassNotes, ClassRepository, ClassStudies, Classes, Ports, Reading,
};
use driving_desktop::backup_host::{Cloud, Report};
use driving_desktop::calendar_host::{Agenda, CalendarHost, CalendarOverview};
use driving_desktop::journal::{Journal, Subject, class_code};
use driving_desktop::wording::{class_message, sentence};
use kernel::{Clock, IdGenerator};
use time::{Duration, OffsetDateTime};

use crate::BackupCenter;
use crate::backup::APPROVAL;

const EVERY: Duration = Duration::minutes(30);
const CANCELLED: &str = "Leitura da agenda cancelada.";
const BUSY: &str = "Já há uma operação da agenda em andamento; espere terminar.";

#[derive(Default)]
struct Memory {
    working: Option<&'static str>,
    cancellable: bool,
    cancel: Cancellation,
    report: Option<Report>,
    calendars: Option<Vec<Agenda>>,
    reading: Option<Reading>,
    // A new connection may be another account, so what was read before cannot be continued.
    connected: bool,
    updated: Option<OffsetDateTime>,
    attempted: Option<OffsetDateTime>,
}

struct Inner {
    backup: BackupCenter,
    repository: Arc<dyn ClassRepository>,
    studies: Arc<dyn ClassStudies>,
    notes: Arc<dyn ClassNotes>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
    journal: Arc<dyn Journal>,
    memory: Mutex<Memory>,
    closing: AtomicBool,
}

#[derive(Clone)]
pub struct CalendarCenter {
    inner: Arc<Inner>,
}

fn report(text: impl Into<String>, failure: bool) -> Option<Report> {
    Some(Report {
        text: text.into(),
        failure,
    })
}

impl CalendarCenter {
    pub fn new(
        backup: BackupCenter,
        repository: Arc<dyn ClassRepository>,
        studies: Arc<dyn ClassStudies>,
        notes: Arc<dyn ClassNotes>,
        clock: Arc<dyn Clock>,
        ids: Arc<dyn IdGenerator>,
        journal: Arc<dyn Journal>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                backup,
                repository,
                studies,
                notes,
                clock,
                ids,
                journal,
                memory: Mutex::default(),
                closing: AtomicBool::new(false),
            }),
        }
    }

    fn classes(&self) -> Classes<'_> {
        Classes::new(Ports {
            repository: self.inner.repository.as_ref(),
            studies: self.inner.studies.as_ref(),
            notes: self.inner.notes.as_ref(),
            clock: self.inner.clock.as_ref(),
            ids: self.inner.ids.as_ref(),
        })
    }

    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.inner.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn record(&self, operation: &'static str, outcome: &'static str) {
        self.inner.journal.record(operation, Subject::App, outcome);
    }

    fn spawn(
        &self,
        label: &'static str,
        cancellable: bool,
        job: impl FnOnce(&Self, &Cancellation) -> Option<Report> + Send + 'static,
    ) {
        let cancel = {
            let mut memory = self.memory();
            if self.inner.closing.load(Ordering::SeqCst) {
                return;
            }
            if memory.working.is_some() {
                memory.report = report(BUSY, true);
                return;
            }
            memory.working = Some(label);
            memory.cancellable = cancellable;
            memory.cancel = Cancellation::default();
            memory.report = None;
            memory.cancel.clone()
        };
        let center = self.clone();
        thread::spawn(move || {
            let outcome = job(&center, &cancel);
            let mut memory = center.memory();
            memory.report = outcome;
            memory.working = None;
            memory.cancellable = false;
        });
    }

    fn source(&self, auth: GoogleAuth, cancel: &Cancellation) -> GoogleCalendar {
        let wait = (self.inner.backup.google().wait)(cancel.clone());
        GoogleCalendar::new(auth, self.inner.clock.clone(), wait, cancel.clone())
    }

    // The names of the calendars, asked again after connecting and when the screen wants them.
    fn fetch_calendars(&self, auth: GoogleAuth, cancel: &Cancellation) -> Result<(), CalendarError> {
        let mut found: Vec<Agenda> = self
            .source(auth, cancel)
            .calendars()?
            .into_iter()
            .map(|calendar| Agenda {
                id: calendar.id,
                name: calendar.name,
            })
            .collect();
        found.sort_by_key(|calendar| calendar.name.to_lowercase());
        self.memory().calendars = Some(found);
        Ok(())
    }

    fn failed(&self, operation: &'static str, error: ClassError) -> Option<Report> {
        self.record(operation, class_code(&error));
        report(class_message(&error), true)
    }
}

impl CalendarHost for CalendarCenter {
    fn overview(&self) -> CalendarOverview {
        let link = self.inner.backup.connection(Feature::Calendar);
        let memory = self.memory();
        let updated = memory.updated.map(|at| {
            let at = at.to_offset(self.inner.clock.local_offset(at));
            format!(
                "{:02}/{:02}/{} {:02}:{:02}",
                at.day(),
                u8::from(at.month()),
                at.year(),
                at.hour(),
                at.minute()
            )
        });
        CalendarOverview {
            link,
            working: memory.working.map(str::to_owned),
            cancellable: memory.cancellable,
            report: memory.report.clone(),
            calendars: memory.calendars.clone(),
            updated,
        }
    }

    fn busy(&self) -> bool {
        let memory = self.memory();
        memory.working.is_some() || memory.reading.is_some()
    }

    fn connect(&self) {
        let auth = match self.inner.backup.auth() {
            Ok(auth) => auth,
            Err(message) => {
                self.memory().report = report(message, true);
                return;
            }
        };
        self.spawn(
            "Aguardando a sua aprovação no navegador…",
            true,
            move |center, cancel| {
                let browser = center.inner.backup.google().browser.clone();
                if let Err(error) = auth.connect(Feature::Calendar, browser.as_ref(), cancel, APPROVAL) {
                    center.record("calendar.connect", "failed");
                    return report(sentence(&error.to_string()), true);
                }
                center.record("calendar.connect", "ok");
                center.memory().connected = true;
                match center.fetch_calendars(auth, cancel) {
                    Ok(()) => report("Conta conectada. Escolha as agendas das aulas.", false),
                    // The adapter answers a cancellation as it answers a lost network.
                    Err(_) if cancel.is_cancelled() => report(CANCELLED, false),
                    Err(error) => center.failed("calendar.list", error.into()),
                }
            },
        );
    }

    fn disconnect(&self) {
        let auth = match self.inner.backup.auth() {
            Ok(auth) => auth,
            Err(message) => {
                self.memory().report = report(message, true);
                return;
            }
        };
        self.spawn("Desconectando…", false, move |center, _| {
            match auth.disconnect(Feature::Calendar) {
                Ok(done) => {
                    center.memory().calendars = None;
                    center.record("calendar.disconnect", if done.revoked { "ok" } else { "not_revoked" });
                    let mut text = "Agenda desconectada. As aulas e as notas continuam aqui.".to_owned();
                    if !done.revoked {
                        text.push_str(
                            " O Google não confirmou a revogação: remova o acesso em \
                             https://myaccount.google.com/connections.",
                        );
                    }
                    if done.other_lost == Some(Feature::Backup) {
                        text.push_str(" O Google também encerrou a autorização do backup: reconecte-a.");
                    }
                    report(text, !done.revoked)
                }
                Err(error) => {
                    center.record("calendar.disconnect", "failed");
                    report(sentence(&error.to_string()), true)
                }
            }
        });
    }

    fn cancel(&self) {
        self.memory().cancel.cancel();
    }

    fn list(&self) {
        let Ok(auth) = self.inner.backup.auth() else {
            return;
        };
        self.spawn("Buscando as agendas…", true, move |center, cancel| {
            match center.fetch_calendars(auth, cancel) {
                Ok(()) => None,
                Err(_) if cancel.is_cancelled() => report(CANCELLED, false),
                Err(error) => center.failed("calendar.list", error.into()),
            }
        });
    }

    fn refresh(&self) {
        self.memory().attempted = Some(self.inner.clock.now_utc());
        if self.inner.backup.connection(Feature::Calendar) != Cloud::Connected {
            return;
        }
        let Ok(auth) = self.inner.backup.auth() else {
            return;
        };
        self.spawn("Lendo a agenda…", true, move |center, cancel| {
            let source = center.source(auth, cancel);
            let read = center.classes().fetch(&source);
            if cancel.is_cancelled() {
                return report(CANCELLED, false);
            }
            match read {
                Ok(reading) => {
                    center.memory().reading = Some(reading);
                    None
                }
                Err(error) => center.failed("calendar.refresh", error),
            }
        });
    }

    fn refresh_if_due(&self) {
        let now = self.inner.clock.now_utc();
        let due = {
            let memory = self.memory();
            memory.working.is_none() && memory.attempted.is_none_or(|at| now - at >= EVERY)
        };
        if due {
            if self
                .classes()
                .selected_calendars()
                .is_ok_and(|chosen| !chosen.is_empty())
            {
                self.refresh();
            } else {
                self.memory().attempted = Some(now);
            }
        }
    }

    fn collect(&self) -> bool {
        let (connected, reading) = {
            let mut memory = self.memory();
            if memory.working.is_some() {
                return false;
            }
            (std::mem::take(&mut memory.connected), memory.reading.take())
        };
        let read = reading.is_some();
        if let Some(reading) = reading {
            match self.classes().apply(reading) {
                Ok(()) => {
                    self.record("calendar.refresh", "ok");
                    self.memory().updated = Some(self.inner.clock.now_utc());
                }
                Err(error) => {
                    let outcome = self.failed("calendar.refresh", error);
                    self.memory().report = outcome;
                }
            }
        }
        if connected {
            if let Err(error) = self.classes().forget_cursors() {
                let outcome = self.failed("calendar.connect", error);
                self.memory().report = outcome;
            } else if self
                .classes()
                .selected_calendars()
                .is_ok_and(|chosen| !chosen.is_empty())
            {
                self.refresh();
            }
        }
        read || connected
    }

    fn shutdown(&self) {
        self.inner.closing.store(true, Ordering::SeqCst);
        let mut memory = self.memory();
        memory.cancel.cancel();
        memory.reading = None;
    }
}
