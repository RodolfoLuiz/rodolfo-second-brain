#![allow(dead_code)]

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;

use adapter_sqlite::Database;
use adapter_system::{FsBlobStore, SystemClock, UuidV7Generator};
use app::{Layout, SpacesReach};
use classes::{ClassEvent, ClassRepository, ClassRule, EventKey};
use kernel::{ClassId, Clock, IdGenerator, NoteId, SpaceId};
use notes::{Note, NoteDraft, Notes, Ports};
use rmcp::model::CallToolRequestParams;
use rmcp::service::RunningService;
use rmcp::transport::TokioChildProcess;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};
use spaces::{SpaceKind, Spaces};
use tempfile::TempDir;
use time::{Duration, OffsetDateTime};
use tokio::runtime::Runtime;

pub const SERVER: &str = env!("CARGO_BIN_EXE_rodolfo-second-brain-mcp");

pub struct World {
    pub layout: Layout,
    pub database: Database,
    pub ids: Arc<dyn IdGenerator>,
    // Last, so that the database is closed before the folder is removed.
    pub folder: TempDir,
}

impl World {
    pub fn new() -> Self {
        Self::in_folder(tempfile::tempdir().expect("folder"))
    }

    pub fn in_folder(folder: TempDir) -> Self {
        let layout = Layout::new(folder.path().to_owned());
        let database = Database::open(&layout.data.database()).expect("database");
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        Self {
            folder,
            layout,
            database,
            ids: Arc::new(UuidV7Generator::new(clock)),
        }
    }

    pub fn spaces<T>(&self, work: impl FnOnce(Spaces<'_>) -> T) -> T {
        work(Spaces::new(&self.database.spaces(), self.ids.as_ref()))
    }

    pub fn study(&self, name: &str) -> SpaceId {
        self.spaces(|spaces| spaces.create(SpaceKind::Study, name))
            .expect("study")
            .id
    }

    pub fn link(&self, one: SpaceId, other: SpaceId) {
        self.spaces(|spaces| spaces.link(one, other)).expect("link");
    }

    pub fn notes<T>(&self, work: impl FnOnce(Notes<'_>) -> T) -> T {
        let spaces = self.database.spaces();
        let reach = SpacesReach(Spaces::new(&spaces, self.ids.as_ref()));
        let repository = self.database.notes();
        let blobs = FsBlobStore::new(self.layout.data.blobs());
        work(Notes::new(Ports {
            repository: &repository,
            reach: &reach,
            blobs: &blobs,
            clock: &SystemClock,
            ids: self.ids.as_ref(),
        }))
    }

    pub fn note(&self, space: SpaceId, title: &str, body: &str) -> NoteId {
        let draft = NoteDraft { title, body, tags: &[] };
        self.notes(|notes| notes.create(space, draft)).expect("note").id
    }

    pub fn read(&self, note: NoteId) -> Note {
        self.notes(|notes| notes.open(note)).expect("open")
    }

    // Caught by a rule of its own.
    pub fn class(&self, study: SpaceId, title: &str) -> ClassId {
        let classes = self.database.classes();
        let mut rules = classes.rules().expect("rules");
        rules.push(ClassRule {
            study,
            prefix: title.to_owned(),
        });
        classes.replace_rules(&rules).expect("rules");
        let class = ClassEvent {
            id: ClassId::from(self.ids.next_id()),
            key: EventKey {
                calendar: "aulas".to_owned(),
                event: title.to_owned(),
            },
            title: title.to_owned(),
            start: OffsetDateTime::UNIX_EPOCH,
            end: OffsetDateTime::UNIX_EPOCH + Duration::HOUR,
            all_day: false,
            removed: false,
            chosen: None,
            note: None,
            reserved: None,
            marked: None,
        };
        let applied = classes.apply(std::slice::from_ref(&class), &[], None);
        applied.expect("class");
        class.id
    }

    pub fn arguments(&self, rest: &[&str]) -> Vec<OsString> {
        let mut arguments = vec![OsString::from("--home"), self.folder.path().into()];
        arguments.extend(rest.iter().map(OsString::from));
        arguments
    }

    pub fn connect(&self, rest: &[&str]) -> Client {
        connect(&self.arguments(rest), &[])
    }

    pub fn log(&self) -> String {
        let logs = self.layout.logs.join("mcp");
        std::fs::read_to_string(logs.join("app.log")).unwrap_or_default()
    }
}

pub struct Client {
    pub runtime: Runtime,
    pub service: RunningService<RoleClient, ()>,
}

// The server holds its working folder until it leaves: closing waits for that.
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.runtime.block_on(self.service.close());
    }
}

pub fn runtime() -> Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
}

pub fn connect(arguments: &[impl AsRef<OsStr>], environment: &[(&str, String)]) -> Client {
    connect_from(None, arguments, environment)
}

pub fn connect_from(
    directory: Option<&Path>,
    arguments: &[impl AsRef<OsStr>],
    environment: &[(&str, String)],
) -> Client {
    let runtime = runtime();
    let service = runtime.block_on(async {
        let mut command = tokio::process::Command::new(SERVER);
        // Set by the tool these tests may be running under.
        command.env_remove("CLAUDE_PROJECT_DIR");
        if let Some(directory) = directory {
            command.current_dir(directory);
        }
        command
            .args(arguments)
            .envs(environment.iter().map(|(name, value)| (name, value)))
            .stderr(Stdio::null());
        let transport = TokioChildProcess::new(command).expect("spawn");
        ().serve(transport).await.expect("initialize")
    });
    Client { runtime, service }
}

pub struct Answer {
    pub failed: bool,
    pub text: String,
    pub value: Value,
}

impl Client {
    pub fn call(&self, tool: &str, arguments: Value) -> Answer {
        let Value::Object(arguments) = arguments else {
            panic!("arguments");
        };
        let request = CallToolRequestParams::new(tool.to_owned()).with_arguments(arguments);
        let result = self.runtime.block_on(self.service.call_tool(request)).expect("call");
        let text: String = result
            .content
            .iter()
            .filter_map(|block| block.as_text().map(|text| text.text.clone()))
            .collect();
        let value = serde_json::from_str(&text).unwrap_or(Value::Null);
        Answer {
            failed: result.is_error == Some(true),
            text,
            value,
        }
    }

    pub fn ok(&self, tool: &str, arguments: Value) -> Value {
        let answer = self.call(tool, arguments);
        assert!(!answer.failed, "{tool}: {}", answer.text);
        answer.value
    }

    pub fn refused(&self, tool: &str, arguments: Value) -> String {
        let answer = self.call(tool, arguments);
        assert!(answer.failed, "{tool}: {}", answer.text);
        answer.text
    }

    pub fn tools(&self) -> Vec<String> {
        let tools = self.runtime.block_on(self.service.list_all_tools()).expect("tools");
        let mut names: Vec<String> = tools.into_iter().map(|tool| tool.name.into_owned()).collect();
        names.sort();
        names
    }
}

pub fn basic(front: &str, back: &str, source: &str) -> Value {
    json!({"type": "basic", "front": front, "back": back, "source": source})
}
