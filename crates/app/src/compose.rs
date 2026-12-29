use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use adapter_epub::ZipEpubInspector;
use adapter_fsrs::FsrsScheduler;
use adapter_sqlite::{OpenError, SqliteSettings, SqliteSpaces};
use adapter_system::{
    DataRoot, FileLog, FolderRepos, FolderTarget, FsBlobStore, SystemClock, UuidV7Generator, open_folder,
};
use brain::Embedder;
use cards::{Studies, StudiesError, StudyState};
use driving_desktop::journal::{Journal, Subject};
use driving_desktop::library::Library;
use driving_desktop::model_host::ModelHost;
use driving_desktop::services::{ClassParts, ProjectParts, Services};
use driving_desktop::tuning_host::{TuningCenter, TuningParts};
use driving_desktop::window::{APP_NAME, StartupFailure};
use kernel::{Clock, IdGenerator, SpaceId};
use notes::{ExportTarget, Reach, ReachError, SpaceReach};
use spaces::Spaces;

use crate::assistant::assistant;
use crate::google_setup::google_setup;
use crate::model::LocalModel;
#[cfg(debug_assertions)]
use crate::test_model::TestModel;
use crate::{
    BackupCenter, BackupParts, CalendarCenter, CardStudies, DataError, IsolatedTrainer, LiveClassNotes,
    LiveProjectNotes, ReadingClasses, ReadingStudies, SpacesClasses, SpacesProjects, SpacesReach, open_data,
};

const HOME_ARGUMENT: &str = "--home";
const HOME_VARIABLE: &str = "RODOLFO_SECOND_BRAIN_HOME";

#[derive(Debug, Clone)]
pub struct Layout {
    pub root: PathBuf,
    pub data: DataRoot,
    pub logs: PathBuf,
    pub webview: PathBuf,
}

impl Layout {
    // Outside the data folder: a downloaded model is never part of a backup.
    pub fn models(&self) -> PathBuf {
        self.root.join("models")
    }
}

impl Layout {
    pub fn new(root: PathBuf) -> Self {
        Self {
            data: DataRoot::new(root.clone()),
            logs: root.join("logs"),
            webview: root.join("webview"),
            root,
        }
    }
}

// An explicit choice never falls back to the user's own folder.
pub fn home_folder(
    arguments: impl IntoIterator<Item = OsString>,
    variable: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    let mut arguments = arguments.into_iter();
    let chosen = match arguments.find(|argument| argument == HOME_ARGUMENT) {
        Some(_) => Some(arguments.next()?),
        None => variable(HOME_VARIABLE),
    };
    let folder = match chosen {
        Some(folder) => PathBuf::from(folder),
        None => PathBuf::from(variable("LOCALAPPDATA")?).join(APP_NAME),
    };
    std::path::absolute(&folder)
        .ok()
        .filter(|_| !folder.as_os_str().is_empty())
}

// WebView2 lets these variables add arguments, such as a debugging port, to the ones the app passes.
pub fn webview_overrides(names: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    let overrides = |name: &OsString| name.to_string_lossy().to_ascii_uppercase().starts_with("WEBVIEW2_");
    names.into_iter().filter(overrides).collect()
}

pub(crate) struct OwnedReach {
    pub spaces: SqliteSpaces,
    pub ids: Arc<dyn IdGenerator>,
}

impl SpaceReach for OwnedReach {
    fn reach(&self, space: SpaceId) -> Result<Reach, ReachError> {
        SpacesReach(Spaces::new(&self.spaces, self.ids.as_ref())).reach(space)
    }
}

struct OwnedStudies {
    spaces: SqliteSpaces,
    ids: Arc<dyn IdGenerator>,
}

impl Studies for OwnedStudies {
    fn state(&self, space: SpaceId) -> Result<StudyState, StudiesError> {
        CardStudies(Spaces::new(&self.spaces, self.ids.as_ref())).state(space)
    }

    fn active_studies(&self) -> Result<Vec<SpaceId>, StudiesError> {
        CardStudies(Spaces::new(&self.spaces, self.ids.as_ref())).active_studies()
    }
}

pub struct LogJournal(pub FileLog);

impl Journal for LogJournal {
    fn record(&self, operation: &'static str, subject: Subject, outcome: &'static str) {
        let subject = match subject {
            Subject::App => String::new(),
            Subject::Note(id) => format!(" note={id}"),
            Subject::Space(id) => format!(" space={id}"),
            Subject::Card(id) => format!(" card={id}"),
        };
        self.0.line(&format!("{operation}{subject} {outcome}"));
    }
}

// The panic payload may quote user text, so only the place is kept.
pub fn log_panics_without_their_message(log: FileLog) {
    std::panic::set_hook(Box::new(move |panic| {
        let at = panic.location().map(|at| {
            let file = std::path::Path::new(at.file()).file_name().unwrap_or_default();
            format!("{}:{}", file.to_string_lossy(), at.line())
        });
        log.line(&format!("app.panic {}", at.unwrap_or_default()));
    }));
}

// The training runs in this same program, started again in a process of its own.
fn isolated_trainer() -> IsolatedTrainer {
    IsolatedTrainer::new(std::env::current_exe().unwrap_or_default())
}

fn export_target(folder: PathBuf) -> Box<dyn ExportTarget> {
    Box::new(FolderTarget::new(folder))
}

fn open_code(error: &DataError) -> &'static str {
    let error = match error {
        DataError::Restore(_) => return "restore_failed",
        DataError::Open(error) => error,
    };
    match error {
        OpenError::Missing(_) => "missing",
        OpenError::NewerVersion { .. } => "newer_version",
        OpenError::OlderVersion { .. } => "older_version",
        OpenError::Backup(_) => "backup_failed",
        OpenError::Migration { .. } => "migration_failed",
        OpenError::Journal(_) => "journal_mode",
        OpenError::Io(_) => "io",
        OpenError::Sqlite(_) => "sqlite",
    }
}

pub fn compose(layout: &Layout, log: FileLog) -> Result<Services, StartupFailure> {
    let journal = Arc::new(LogJournal(log));
    let database = open_data(&layout.data).map_err(|error| {
        journal.record("database.open", Subject::App, open_code(&error));
        StartupFailure {
            message: explain(&error),
        }
    })?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let ids: Arc<dyn IdGenerator> = Arc::new(UuidV7Generator::new(Arc::clone(&clock)));
    let blobs = Arc::new(FsBlobStore::new(layout.data.blobs()));
    let backup = Arc::new(BackupCenter::new(BackupParts {
        data: layout.data.clone(),
        database: database.clone(),
        clock: Arc::clone(&clock),
        ids: Arc::clone(&ids),
        journal: journal.clone(),
        google: google_setup(),
    }));
    let studies: Arc<dyn Studies> = Arc::new(OwnedStudies {
        spaces: database.spaces(),
        ids: Arc::clone(&ids),
    });
    let class_repository: Arc<dyn classes::ClassRepository> = Arc::new(database.classes());
    let class_studies: Arc<dyn classes::ClassStudies> = Arc::new(SpacesClasses(Arc::new(database.spaces())));
    let class_notes: Arc<dyn classes::ClassNotes> = Arc::new(LiveClassNotes {
        repository: Arc::new(database.notes()),
        reach: Arc::new(OwnedReach {
            spaces: database.spaces(),
            ids: Arc::clone(&ids),
        }),
        blobs: blobs.clone(),
        clock: Arc::clone(&clock),
        ids: Arc::clone(&ids),
    });
    let library = Library {
        books: Arc::new(database.books()),
        studies: Arc::new(ReadingStudies(Arc::new(database.spaces()))),
        classes: Arc::new(ReadingClasses {
            repository: class_repository.clone(),
            studies: class_studies.clone(),
            notes: class_notes.clone(),
            clock: Arc::clone(&clock),
            ids: Arc::clone(&ids),
        }),
        inspector: Arc::new(ZipEpubInspector::default()),
        blobs: blobs.clone(),
        clock: Arc::clone(&clock),
        ids: Arc::clone(&ids),
    };
    let classes = ClassParts {
        calendar: Arc::new(CalendarCenter::new(
            backup.as_ref().clone(),
            class_repository.clone(),
            class_studies.clone(),
            class_notes.clone(),
            Arc::clone(&clock),
            Arc::clone(&ids),
            journal.clone(),
        )),
        repository: class_repository,
        studies: class_studies,
        notes: class_notes,
    };
    let (model, embedder) = search_model(layout, journal.clone());
    let projects = ProjectParts {
        repository: Arc::new(database.projects()),
        spaces: Arc::new(SpacesProjects(Arc::new(database.spaces()))),
        notes: Arc::new(LiveProjectNotes(Arc::new(database.notes()))),
        locator: Arc::new(FolderRepos),
        open_folder,
    };
    let tuning = TuningCenter::new(TuningParts {
        cards: Arc::new(database.cards()),
        models: Arc::new(database.models()),
        studies: Arc::clone(&studies),
        scheduler: Arc::new(FsrsScheduler),
        trainer: Arc::new(isolated_trainer()),
        clock: Arc::clone(&clock),
        ids: Arc::clone(&ids),
        journal: journal.clone(),
    });
    Ok(Services {
        tuning,
        classes,
        projects,
        backup,
        assistant: assistant(&database, layout, Arc::clone(&studies), &clock, &ids, embedder),
        library,
        model,
        cards: Arc::new(database.cards()),
        studies,
        card_images: Arc::new(database.cards()),
        scheduler: Arc::new(FsrsScheduler),
        spaces: Arc::new(database.spaces()),
        graph: Arc::new(database.brain()),
        questions: Arc::new(database.evaluation()),
        notes: Arc::new(database.notes()),
        reach: Arc::new(OwnedReach {
            spaces: database.spaces(),
            ids: Arc::clone(&ids),
        }),
        blobs,
        settings: Arc::new(SqliteSettings::new(database)),
        clock,
        ids,
        export_target,
        journal,
    })
}

type SearchModel = (Arc<dyn ModelHost>, Arc<dyn Embedder>);

fn search_model(layout: &Layout, journal: Arc<dyn Journal>) -> SearchModel {
    #[cfg(debug_assertions)]
    if let Some(double) = TestModel::from_environment() {
        let double = Arc::new(double);
        return (double.clone(), double);
    }
    let model = Arc::new(LocalModel::new(layout, journal));
    let embedder = Arc::new(model.embedder());
    (model, embedder)
}

// The migration cause quotes whole SQL scripts, which would bury where the copy is.
fn explain(error: &DataError) -> String {
    let message = match error {
        DataError::Open(OpenError::Migration { backup, .. }) => {
            let copy = backup
                .as_ref()
                .map(|path| format!("; há uma cópia em {}", path.display()));
            format!(
                "a atualização dos dados falhou e os dados anteriores continuam intactos{}",
                copy.unwrap_or_default()
            )
        }
        other => other.to_string(),
    };
    let mut letters = message.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    format!("{first}{}.", letters.as_str().trim_end_matches('.'))
}
