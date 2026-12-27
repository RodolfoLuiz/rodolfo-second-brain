#![cfg(test)]

mod support;

use std::ffi::OsString;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use adapter_llm::{ClaudeCode, ClaudeCodeConfig};
use adapter_sqlite::SqliteSettings;
use adapter_system::SystemClock;
use app::CardStudies;
use cards::{CardDraft, DraftInbox, DraftRepository};
use kernel::{Sha256, SourceRef, SpaceId, SyncRunId};
use serde_json::{Value, json};
use spaces::Spaces;
use support::{SERVER, World};
use sync::{
    CancelToken, DEFAULT_PROVIDER, ExcerptError, ExcerptRef, ExcerptSource, Failure, JobState, LlmConfig, Providers,
    Step, SyncRepository, TaskConfig, TaskEnvelope, TaskKind, UntrustedText, Worker, WorkerPorts,
};
use tempfile::TempDir;
use testkit::build_fake_claude;

fn fake() -> &'static Path {
    static FAKE: OnceLock<PathBuf> = OnceLock::new();
    FAKE.get_or_init(|| build_fake_claude(&Path::new(env!("CARGO_TARGET_TMPDIR")).join("fake-claude-app")))
}

struct Text;

impl ExcerptSource for Text {
    fn text(&self, _: SpaceId, _: &ExcerptRef) -> Result<Option<UntrustedText>, ExcerptError> {
        Ok(Some(UntrustedText::new("O gradiente aponta para a maior subida.")))
    }
}

struct Generation {
    world: World,
    record: TempDir,
    study: SpaceId,
    excerpt: ExcerptRef,
    providers: Providers,
    run: SyncRunId,
}

fn request(id: u32, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

fn tool(id: u32, name: &str, arguments: Value) -> String {
    request(id, "tools/call", json!({"name": name, "arguments": arguments}))
}

impl Generation {
    fn new(plan: &str) -> Self {
        let world = World::new();
        let study = world.study("ML");
        let note = world.note(study, "Gradiente", "texto");
        let record = tempfile::tempdir().expect("record");
        fs::write(record.path().join("plan"), plan).expect("plan");
        let mut environment: Vec<(OsString, OsString)> = std::env::vars_os().collect();
        environment.push(("FAKE_CLAUDE_DIR".into(), record.path().into()));
        let provider = ClaudeCode::new(ClaudeCodeConfig {
            executable: Some(fake().to_owned()),
            mcp_server: SERVER.into(),
            mcp_arguments: world.arguments(&[]),
            scratch: record.path().join("scratch"),
            environment,
        });
        let mut providers = Providers::default();
        providers.register_cards(DEFAULT_PROVIDER, Arc::new(provider));
        let excerpt = ExcerptRef {
            source: SourceRef::note(note),
            hash: Sha256::from_bytes([9; 32]),
        };
        let mut generation = Self {
            world,
            record,
            study,
            excerpt,
            providers,
            run: SyncRunId::from(kernel::UuidV7::from_parts(1, [1; 10])),
        };
        let run = generation.with_worker(|worker| worker.enqueue(study, std::slice::from_ref(&generation.excerpt)));
        generation.run = run.expect("enqueue").expect("run");
        generation
    }

    fn with_worker<T>(&self, work: impl FnOnce(Worker<'_>) -> T) -> T {
        let database = &self.world.database;
        let spaces = database.spaces();
        let studies = CardStudies(Spaces::new(&spaces, self.world.ids.as_ref()));
        let (queue, inbox, origins) = (database.sync_queue(), database.drafts(), database.origins());
        let settings = SqliteSettings::new(database.clone());
        work(Worker::new(WorkerPorts {
            queue: &queue,
            inbox: &inbox,
            studies: &studies,
            origins: &origins,
            excerpts: &Text,
            providers: &self.providers,
            config: LlmConfig::new(&settings),
            clock: &SystemClock,
            ids: self.world.ids.as_ref(),
            meaning: None,
        }))
    }

    fn timeout(&self, timeout: Duration) {
        let settings = SqliteSettings::new(self.world.database.clone());
        let config = TaskConfig {
            timeout,
            ..TaskConfig::default()
        };
        LlmConfig::new(&settings)
            .set(TaskKind::CardGeneration, config)
            .expect("config");
    }

    fn step(&self) -> Step {
        self.with_worker(|worker| worker.run_next(self.study, self.run, &CancelToken::default()))
            .expect("step")
    }

    fn requests(&self, lines: &[String]) {
        fs::write(self.record.path().join("requests"), lines.join("\n")).expect("requests");
    }

    fn responses(&self) -> Vec<Value> {
        let text = fs::read_to_string(self.record.path().join("responses")).expect("responses");
        text.lines()
            .map(|line| serde_json::from_str(line).expect("response"))
            .collect()
    }

    fn visible(&self) -> Vec<CardDraft> {
        self.world.database.drafts().drafts(self.study).expect("drafts")
    }

    fn stored(&self) -> usize {
        self.world
            .database
            .drafts()
            .shelf(self.study)
            .expect("shelf")
            .drafts
            .len()
    }

    fn job(&self) -> (JobState, Option<Failure>) {
        let run = self.world.database.sync_queue().run(self.study, self.run).expect("run");
        (run.tasks[0].state, run.tasks[0].failure)
    }
}

fn wait_until(what: &str, ready: impl Fn() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < Duration::from_secs(30), "{what}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn card(front: &str) -> Value {
    json!({"type": "basic", "front": front, "back": "resposta"})
}

#[test]
fn drafts_proposed_through_the_tools_appear_only_when_the_task_finishes() {
    let generation = Generation::new("mcp");
    let other = generation.world.note(generation.study, "Outra", "segredo");
    let mut foreign = card("Pergunta de outra origem?");
    foreign["source"] = json!(format!("note:{other}"));
    generation.requests(&[
        tool(1, "get_card_rules", json!({})),
        tool(2, "propose_cards", json!({"cards": [card("Por que subir?"), foreign]})),
    ]);
    fs::write(generation.record.path().join("wait"), "").expect("wait");

    let step = thread::scope(|scope| {
        let running = scope.spawn(|| generation.step());
        wait_until("responses", || generation.record.path().join("responses").exists());
        let during = (generation.visible().len(), generation.stored());
        fs::write(generation.record.path().join("release"), "").expect("release");
        assert_eq!(during, (0, 1));
        running.join().expect("worker")
    });

    assert!(matches!(step, Step::Completed(_)), "{step:?}");
    assert_eq!(generation.job(), (JobState::Done, None));
    let drafts = generation.visible();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].source(), &generation.excerpt.source);
    assert_eq!(drafts[0].record().excerpt, Some(generation.excerpt.hash));
    assert_eq!(drafts[0].record().ticket.map(|ticket| ticket.attempt), Some(1));
    let answer = generation.responses()[2].to_string();
    assert!(
        answer.contains("\\\"rejected\\\":[{") && answer.contains("desta tarefa"),
        "{answer}"
    );
}

#[test]
fn leitura_de_notas_na_geracao() {
    let generation = Generation::new("mcp");
    let note = generation.world.note(generation.study, "Privada", "SEGREDO");
    generation.requests(&[
        request(1, "tools/list", json!({})),
        tool(2, "read_note", json!({"id": note.to_string()})),
        tool(3, "list_notes", json!({})),
        tool(4, "propose_cards", json!({"cards": []})),
    ]);

    let step = generation.step();

    assert!(matches!(step, Step::Completed(_)), "{step:?}");
    let responses = generation.responses();
    let mut names: Vec<&str> = responses[1]["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["find_similar_cards", "get_card_rules", "propose_cards"]);
    for refused in &responses[2..4] {
        assert!(refused.get("error").is_some(), "{refused}");
    }
    assert!(!responses.iter().any(|one| one.to_string().contains("SEGREDO")));
}

#[test]
fn a_failure_after_proposing_leaves_the_task_pending_without_drafts() {
    let generation = Generation::new("mcp 1");
    generation.requests(&[tool(1, "propose_cards", json!({"cards": [card("Por que subir?")]}))]);
    let quota = r#"{"type":"result","subtype":"success","is_error":true,"api_error_status":429}"#;
    fs::write(generation.record.path().join("stdout"), quota).expect("stdout");

    assert_eq!(generation.step(), Step::Stopped(Failure::Quota));

    assert_eq!(generation.job(), (JobState::Pending, Some(Failure::Quota)));
    assert_eq!((generation.visible().len(), generation.stored()), (0, 0));
}

#[test]
fn tempo_esgotado() {
    let generation = Generation::new("hang");
    generation.timeout(Duration::from_secs(10));
    let started = Instant::now();

    assert_eq!(generation.step(), Step::Held(Failure::TimedOut));

    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(generation.job(), (JobState::Pending, Some(Failure::TimedOut)));
    assert_eq!(generation.stored(), 0);
    for depth in [1, 2] {
        let path = generation.record.path().join(format!("alive-{depth}"));
        let file = File::options().write(true).open(path).expect("lock file");
        wait_until("descendant still alive", || file.try_lock().is_ok());
    }
}

#[test]
fn a_task_that_is_no_longer_running_takes_no_proposals() {
    let generation = Generation::new("print");
    let run = generation
        .world
        .database
        .sync_queue()
        .run(generation.study, generation.run);
    let task = &run.expect("run").tasks[0];
    let envelope = TaskEnvelope {
        ticket: cards::Ticket {
            run: generation.run,
            item: task.item,
            attempt: 1,
        },
        source: generation.excerpt.source.clone(),
        hash: generation.excerpt.hash,
    };
    let space = generation.study.to_string();
    let arguments = generation
        .world
        .arguments(&["--space", &space, "--profile", "cards", "--task"]);
    let client = support::connect(&arguments, &[("RSB_TASK", envelope.encode())]);

    let refusal = client.refused("propose_cards", json!({"cards": [card("Por que subir?")]}));

    assert!(refusal.contains("andamento"), "{refusal}");
    assert_eq!(generation.stored(), 0);
}
