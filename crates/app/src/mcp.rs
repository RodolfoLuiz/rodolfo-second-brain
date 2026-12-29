use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use adapter_embeddings::Device;
use adapter_epub::ZipEpubInspector;
use adapter_sqlite::{Database, OpenError};
use adapter_system::{FileLog, FolderRepos, FsBlobStore, SystemClock, UuidV7Generator};
use brain::Embedder;
use cards::{Meaning, ProposalPorts, Proposals};
use driving_desktop::card_meaning::CardMeaning;
use driving_desktop::search::IdleModel;
use driving_mcp::{Journal, Options, Profile, RepositoryScope, Session, Sessions, Task, Unavailable};
use kernel::{Clock, IdGenerator, NoteId, SpaceId};
use notes::{Notes, Ports};
use projects::Projects;
use reading::Reading;
use spaces::Spaces;
use sync::{RECEIPT_VARIABLE, TASK_VARIABLE, TaskEnvelope};

use crate::compose::{LogJournal, OwnedReach};
use crate::model::LocalModel;
#[cfg(debug_assertions)]
use crate::test_model::TestModel;
use crate::{
    CardStudies, Layout, LiveClassNotes, LiveProjectNotes, ReadingClasses, ReadingStudies, SpacesClasses,
    SpacesProjects, SpacesReach,
};

const IDLE_CHECK: Duration = Duration::from_secs(30);

const USAGE: &str =
    "uso: rodolfo-second-brain-mcp [--home <pasta>] --space <nome ou id> [--space ...] [--profile cards]";

// A client that never searches never loads the model, and one that stops searching gives its memory back.
fn watched(embedder: Arc<dyn Embedder>) -> Arc<IdleModel> {
    let model = Arc::new(IdleModel::new(embedder));
    let watched = Arc::clone(&model);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(IDLE_CHECK);
            watched.release_if_idle(Instant::now());
        }
    });
    model
}

struct McpSessions {
    model: Arc<IdleModel>,
    // Absent while cards are being generated, when the app compares them itself.
    meaning: Option<CardMeaning>,
    layout: Layout,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
}

// Opened per call, so the app can migrate or restore in between. Never recovers anything.
impl Sessions for McpSessions {
    fn with(&self, run: &mut dyn FnMut(Session<'_>)) -> Result<(), Unavailable> {
        if self.layout.data.exchange_pending() {
            return Err(Unavailable::Restoring);
        }
        let database = Database::open_held(&self.layout.data.database()).map_err(|error| match error {
            OpenError::Missing(_) => Unavailable::Missing,
            OpenError::OlderVersion { .. } => Unavailable::Older,
            OpenError::NewerVersion { .. } => Unavailable::Newer,
            _ => Unavailable::Failed,
        })?;
        let spaces = database.spaces();
        let notes = database.notes();
        let inbox = database.drafts();
        let origins = database.origins();
        let index = database.brain();
        let asking = self.model.lease.asking(self.model.embedder.as_ref());
        let blobs = FsBlobStore::new(self.layout.data.blobs());
        let books = database.books();
        let shelves = ReadingStudies(Arc::new(database.spaces()));
        let classes = ReadingClasses {
            repository: Arc::new(database.classes()),
            studies: Arc::new(SpacesClasses(Arc::new(database.spaces()))),
            notes: Arc::new(LiveClassNotes {
                repository: Arc::new(database.notes()),
                reach: Arc::new(OwnedReach {
                    spaces: database.spaces(),
                    ids: Arc::clone(&self.ids),
                }),
                blobs: Arc::new(blobs.clone()),
                clock: Arc::clone(&self.clock),
                ids: Arc::clone(&self.ids),
            }),
            clock: Arc::clone(&self.clock),
            ids: Arc::clone(&self.ids),
        };
        let spaces = Spaces::new(&spaces, self.ids.as_ref());
        let reach = SpacesReach(spaces);
        let studies = CardStudies(spaces);
        run(Session {
            spaces,
            notes: Notes::new(Ports {
                repository: &notes,
                reach: &reach,
                blobs: &blobs,
                clock: self.clock.as_ref(),
                ids: self.ids.as_ref(),
            }),
            proposals: Proposals::new(ProposalPorts {
                inbox: &inbox,
                studies: &studies,
                origins: &origins,
                clock: self.clock.as_ref(),
                ids: self.ids.as_ref(),
                meaning: self.meaning.as_ref().map(|meaning| meaning as &dyn Meaning),
            }),
            classes: classes.classes(),
            reading: Reading::new(reading::Ports {
                repository: &books,
                studies: &shelves,
                classes: &classes,
                inspector: &ZipEpubInspector::default(),
                blobs: &blobs,
                clock: self.clock.as_ref(),
                ids: self.ids.as_ref(),
            }),
            index: &index,
            embedder: &asking,
        });
        Ok(())
    }
}

// Read once, at start. A database that cannot be read gives no scope; the calls then say why.
struct LinkedProjects<'a> {
    layout: &'a Layout,
    clock: &'a dyn Clock,
    ids: &'a dyn IdGenerator,
}

impl RepositoryScope for LinkedProjects<'_> {
    fn spaces(&self, directory: &Path) -> Vec<String> {
        if self.layout.data.exchange_pending() {
            return Vec::new();
        }
        let Ok(database) = Database::open_held(&self.layout.data.database()) else {
            return Vec::new();
        };
        let repository = database.projects();
        let spaces = SpacesProjects(Arc::new(database.spaces()));
        let notes = LiveProjectNotes(Arc::new(database.notes()));
        let projects = Projects::new(projects::Ports {
            repository: &repository,
            spaces: &spaces,
            notes: &notes,
            locator: &FolderRepos,
            clock: self.clock,
            ids: self.ids,
        });
        let found = projects.projects_at(directory).unwrap_or_default();
        found.iter().map(ToString::to_string).collect()
    }
}

// On the processor: the app keeps the graphics card, and each client would take another 2.5 GB of it.
fn embedder(layout: &Layout) -> Arc<dyn Embedder> {
    #[cfg(debug_assertions)]
    if let Some(double) = TestModel::from_environment() {
        return Arc::new(double);
    }
    let journal = Arc::new(LogJournal(FileLog::new(layout.logs.join("mcp"), 1024 * 1024, 3)));
    Arc::new(LocalModel::new(layout, journal).embedder_on(Device::Cpu))
}

struct McpJournal(FileLog);

impl Journal for McpJournal {
    fn record(&self, tool: &'static str, space: Option<SpaceId>, note: Option<NoteId>, outcome: &'static str) {
        let space = space.map(|id| format!(" space={id}")).unwrap_or_default();
        let note = note.map(|id| format!(" note={id}")).unwrap_or_default();
        self.0.line(&format!("{tool}{space}{note} {outcome}"));
    }
}

#[derive(Debug)]
struct Arguments {
    spaces: Vec<String>,
    profile: Profile,
    task: bool,
}

fn parse(arguments: &[OsString]) -> Option<Arguments> {
    let mut parsed = Arguments {
        spaces: Vec::new(),
        profile: Profile::Full,
        task: false,
    };
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().and_then(|value| value.to_str());
        match argument.to_str()? {
            "--home" => {
                arguments.next()?;
            }
            "--space" => parsed.spaces.push(value()?.to_owned()),
            "--profile" if value()? == "cards" => parsed.profile = Profile::Cards,
            "--task" => parsed.task = true,
            _ => return None,
        }
    }
    let bound = parsed.profile == Profile::Cards && parsed.spaces.len() == 1;
    (!parsed.task || bound).then_some(parsed)
}

pub struct Mcp {
    pub layout: Layout,
    pub server: driving_mcp::Server,
}

pub fn compose_mcp(
    arguments: &[OsString],
    variable: impl Fn(&str) -> Option<OsString>,
    directory: Option<PathBuf>,
) -> Result<Mcp, &'static str> {
    let parsed = parse(arguments).ok_or(USAGE)?;
    let home = crate::home_folder(arguments.iter().cloned(), &variable).ok_or(USAGE)?;
    let layout = Layout::new(home);
    let task = if parsed.task {
        let envelope = variable(TASK_VARIABLE)
            .and_then(|text| TaskEnvelope::decode(text.to_str()?))
            .ok_or("a tarefa de geração não foi informada ao servidor")?;
        let receipt = variable(RECEIPT_VARIABLE).map(PathBuf::from);
        Some(Task { envelope, receipt })
    } else {
        None
    };
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let model = watched(embedder(&layout));
    let meaning = task
        .is_none()
        .then(|| CardMeaning::new(Arc::clone(&model.embedder), Arc::clone(&model.lease)));
    let sessions = McpSessions {
        model,
        meaning,
        layout: layout.clone(),
        clock: Arc::clone(&clock),
        ids: Arc::new(UuidV7Generator::new(clock)),
    };
    let mut spaces = parsed.spaces;
    // Claude Code names the project folder and does not promise the directory it starts servers in.
    let directory = variable("CLAUDE_PROJECT_DIR").map(PathBuf::from).or(directory);
    if spaces.is_empty()
        && let Some(directory) = directory
    {
        let linked = LinkedProjects {
            layout: &layout,
            clock: sessions.clock.as_ref(),
            ids: sessions.ids.as_ref(),
        };
        spaces = linked.spaces(&directory);
    }
    let log = FileLog::new(layout.logs.join("mcp"), 1024 * 1024, 3);
    crate::log_panics_without_their_message(log.clone());
    let options = Options {
        spaces,
        profile: parsed.profile,
        task,
    };
    let server = driving_mcp::Server::new(options, Arc::new(sessions), Arc::new(McpJournal(log)));
    Ok(Mcp { layout, server })
}
