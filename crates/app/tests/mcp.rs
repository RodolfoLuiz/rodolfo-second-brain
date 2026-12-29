#![cfg(test)]

mod support;

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use adapter_sqlite::Database;
use adapter_system::FileLog;
use app::compose;
use brain::{Chunk, ChunkIndex, EmbedError, Embedder, Model, ModelName};
use cards::{DraftRepository, DraftState};
use classes::{ClassNote, ClassRepository};
use kernel::{AnnotationId, Cfi, ChunkId, ClassId, NoteId, Sha256, SourceRef, SpaceId};
use notes::{Author, NoteEdit};
use reading::{Anchor, Annotation, Book, BookRepository, Color, Mark, StudyBook, Text};
use serde_json::{Value, json};
use support::{Client, SERVER, World, basic, connect};

const ALL_TOOLS: [&str; 11] = [
    "create_note",
    "find_similar_cards",
    "get_card_rules",
    "list_classes",
    "list_notes",
    "list_spaces",
    "propose_cards",
    "read_class",
    "read_note",
    "search_brain",
    "update_tool_note",
];

fn source(note: NoteId) -> String {
    format!("note:{note}")
}

fn drafts(world: &World, space: SpaceId) -> Vec<cards::CardDraft> {
    world.database.drafts().drafts(space).expect("drafts")
}

#[test]
fn espaco_nao_autorizado() {
    let world = World::new();
    let ml = world.study("ML");
    let french = world.study("Francês");
    let secret = world.note(french, "Verbos", "être e avoir");
    let client = world.connect(&["--space", "ML"]);

    let existing = client.refused("list_notes", json!({"space": "Francês"}));
    let absent = client.refused("list_notes", json!({"space": "Alemão"}));
    let by_id = client.refused("list_notes", json!({"space": french.to_string()}));

    assert_eq!(existing, absent);
    assert_eq!(existing, by_id);
    assert!(!existing.contains("Franc"), "{existing}");
    let foreign = client.refused("read_note", json!({"id": secret.to_string()}));
    let unknown = client.refused("read_note", json!({"id": ml.to_string()}));
    assert_eq!(foreign, unknown);
    let listed = client.ok("list_spaces", json!({}));
    assert_eq!(listed["spaces"].as_array().map(Vec::len), Some(1));
    assert_eq!(listed["spaces"][0]["id"], ml.to_string());
    let proposal = json!({"cards": [basic("Por que être?", "Porque sim", &source(secret))]});
    let answer = client.ok("propose_cards", proposal);
    assert_eq!(answer["accepted"].as_array().map(Vec::len), Some(0));
    assert_eq!(drafts(&world, french), []);
}

#[test]
fn a_link_does_not_authorize_the_linked_space() {
    let world = World::new();
    let ml = world.study("ML");
    let statistics = world.study("Estatística");
    world.link(ml, statistics);
    let note = world.note(statistics, "Média", "soma dividida");
    let client = world.connect(&["--space", "ML"]);

    assert_eq!(client.ok("list_notes", json!({}))["total"], 0);
    client.refused("read_note", json!({"id": note.to_string()}));
    client.refused("list_notes", json!({"space": "Estatística"}));
}

#[test]
fn conexao_sem_escopo() {
    let world = World::new();
    world.study("ML");
    let client = world.connect(&[]);

    for (tool, arguments) in [
        ("list_spaces", json!({})),
        ("list_notes", json!({"space": "ML"})),
        ("create_note", json!({"space": "ML", "title": "x", "body": ""})),
        ("get_card_rules", json!({"space": "ML"})),
    ] {
        let refusal = client.refused(tool, arguments);
        assert!(refusal.contains("--space"), "{tool}: {refusal}");
        assert!(!refusal.contains("ML"), "{refusal}");
    }
    assert_eq!(
        world
            .notes(|notes| notes.list(world.spaces(|s| s.list()).expect("list")[0].id))
            .expect("notes"),
        []
    );
}

#[test]
fn espaco_nao_indicado() {
    let world = World::new();
    let ml = world.study("ML");
    let rl = world.study("RL");
    world.study("Francês");
    let client = world.connect(&["--space", "ML", "--space", &rl.to_string()]);

    let refusal = client.refused("create_note", json!({"title": "Nova", "body": "texto"}));

    for expected in ["ML", "RL", &ml.to_string(), &rl.to_string()] {
        assert!(refusal.contains(expected), "{refusal}");
    }
    assert!(!refusal.contains("Franc"), "{refusal}");
    for space in [ml, rl] {
        assert_eq!(world.notes(|notes| notes.list(space)).expect("list"), []);
    }
    client.ok("create_note", json!({"space": "rl", "title": "Nova", "body": "texto"}));
    assert_eq!(world.notes(|notes| notes.list(rl)).expect("list").len(), 1);
}

#[test]
fn proposta_recusada() {
    let world = World::new();
    let ml = world.study("ML");
    let note = world.note(ml, "Gradiente", "desce");
    let client = world.connect(&["--space", "ML"]);
    let long = "a".repeat(301);
    let mut cards = vec![
        basic(&long, "curta", &source(note)),
        basic("Por que descer?", "", &source(note)),
        json!({"type": "cloze", "text": "sem lacuna", "source": source(note)}),
        json!({"type": "basic", "front": "Sem origem?", "back": "nada"}),
        json!({"type": "basic", "front": "Sem verso?"}),
        json!({"type": "basic", "front": "x", "back": "y", "source": "isso não é origem"}),
    ];
    cards.push(basic("O que acontece se o passo crescer?", "Diverge", &source(note)));

    let answer = client.ok("propose_cards", json!({"cards": cards}));

    assert_eq!(answer["accepted"].as_array().map(Vec::len), Some(1));
    assert_eq!(answer["accepted"][0]["index"], 6);
    let rejected = answer["rejected"].as_array().expect("rejected");
    let of = |index: u64| {
        rejected
            .iter()
            .find(|one| one["index"] == index)
            .unwrap_or_else(|| panic!("{index}: {rejected:?}"))
    };
    assert_eq!(of(0)["field"], "front");
    assert_eq!(of(0)["limit"], 300);
    assert!(of(0)["reason"].as_str().is_some_and(|reason| reason.contains("300")));
    assert_eq!(of(1)["field"], "back");
    assert_eq!(of(2)["field"], "text");
    assert_eq!(of(3)["field"], "source");
    assert_eq!(of(4)["field"], "card");
    assert_eq!(of(5)["field"], "source");
    assert_eq!(rejected.len(), 6);
    assert_eq!(drafts(&world, ml).len(), 1);
}

#[test]
fn consultar_orientacoes() {
    let world = World::new();
    let ml = world.study("ML");
    let french = world.study("Francês");
    let ours = world.note(ml, "Gradiente", "desce");
    let theirs = world.note(french, "Verbos", "être");
    let both = world.connect(&["--space", "ML", "--space", "Francês"]);
    for (space, note, front) in [("ML", ours, "Por que descer?"), ("Francês", theirs, "Pourquoi être?")] {
        both.ok(
            "propose_cards",
            json!({"space": space, "cards": [basic(front, "porque", &source(note))]}),
        );
    }
    for space in [ml, french] {
        let mut draft = drafts(&world, space).remove(0);
        draft.discard(draft.record().created_at).expect("discard");
        world.database.drafts().save(&draft, 1).expect("save");
        assert_eq!(drafts(&world, space)[0].state(), DraftState::Discarded);
    }
    let client = world.connect(&["--space", "ML"]);

    let rules = client.ok("get_card_rules", json!({}));

    assert_eq!(rules["rules"].as_array().map(Vec::len), Some(6));
    assert_eq!(rules["max_question"], 300);
    assert_eq!(rules["max_answer"], 600);
    assert_eq!(rules["per_excerpt"], 10);
    let examples = rules["examples"].as_array().expect("examples");
    assert_eq!(examples.len(), 1);
    assert_eq!(examples[0]["outcome"], "discarded");
    assert_eq!(examples[0]["content"]["front"], "Por que descer?");
    assert!(!rules.to_string().contains("Pourquoi"));
}

#[test]
fn similar_cards_come_only_from_the_study() {
    let world = World::new();
    let ml = world.study("ML");
    let french = world.study("Francês");
    let note = world.note(ml, "Gradiente", "desce");
    let foreign = world.note(french, "Gradiente", "monte");
    let both = world.connect(&["--space", "ML", "--space", "Francês"]);
    let front = "Por que o gradiente aponta para a subida?";
    both.ok(
        "propose_cards",
        json!({"space": "ML", "cards": [basic(front, "a", &source(note))]}),
    );
    let other = "Por que o gradiente aponta para a subida mais íngreme?";
    both.ok(
        "propose_cards",
        json!({"space": "Francês", "cards": [basic(other, "b", &source(foreign))]}),
    );
    let client = world.connect(&["--space", "ML"]);

    let found = client.ok(
        "find_similar_cards",
        json!({"card": {"type": "basic", "front": "Por que o gradiente aponta para subida?", "back": "x"}}),
    );

    let similar = found["similar"].as_array().expect("similar");
    assert_eq!(similar.len(), 1);
    assert_eq!(similar[0]["kind"], "draft");
    assert_eq!(similar[0]["content"]["front"], front);
    assert_eq!(drafts(&world, ml).len(), 1);
}

#[test]
fn a_user_note_stays_as_it_was_and_a_tool_note_is_updated_with_its_revision() {
    let world = World::new();
    let ml = world.study("ML");
    let mine = world.note(ml, "Minha", "escrita pelo usuário, cita [[Da ferramenta]]");
    let before = world.read(mine);
    let client = world.connect(&["--space", "ML"]);

    let read = client.ok("read_note", json!({"id": mine.to_string()}));
    assert_eq!(read["editable"], false);
    let refusal = client.refused(
        "update_tool_note",
        json!({"id": mine.to_string(), "revision": 1, "body": "apagada"}),
    );
    assert!(refusal.contains("usuário"), "{refusal}");
    assert_eq!(world.read(mine), before);

    let created = client.ok(
        "create_note",
        json!({"title": "Da ferramenta", "body": "v1", "tags": ["llm"]}),
    );
    let id: NoteId = created["id"].as_str().expect("id").parse().expect("note");
    assert_eq!(world.read(id).author, Author::Tool);
    assert_eq!(created["revision"], 1);
    client.ok(
        "update_tool_note",
        json!({"id": id.to_string(), "revision": 1, "body": "v2"}),
    );
    let conflict = client.refused(
        "update_tool_note",
        json!({"id": id.to_string(), "revision": 1, "body": "v3"}),
    );
    assert!(
        conflict.contains("revisão") || conflict.contains("outra gravação"),
        "{conflict}"
    );
    client.ok(
        "update_tool_note",
        json!({"id": id.to_string(), "revision": 2, "title": "Outro nome"}),
    );
    assert_eq!(world.read(id).body.as_str(), "v2");
    assert_eq!(world.read(mine), before);

    let edit = NoteEdit {
        body: Some("agora é do usuário"),
        ..NoteEdit::default()
    };
    world.notes(|notes| notes.save(id, 3, edit)).expect("user edit");
    client.refused(
        "update_tool_note",
        json!({"id": id.to_string(), "revision": 4, "body": "v4"}),
    );
    assert_eq!(world.read(id).body.as_str(), "agora é do usuário");
}

#[test]
fn the_cards_profile_offers_only_the_card_tools() {
    let world = World::new();
    world.study("ML");
    let note_tools = world.connect(&["--space", "ML"]);
    let cards = world.connect(&["--space", "ML", "--profile", "cards"]);

    assert_eq!(note_tools.tools(), ALL_TOOLS);
    assert_eq!(cards.tools(), ["find_similar_cards", "get_card_rules", "propose_cards"]);
    for tool in [
        "list_spaces",
        "list_notes",
        "read_note",
        "create_note",
        "update_tool_note",
    ] {
        let request = rmcp::model::CallToolRequestParams::new(tool);
        assert!(
            cards.runtime.block_on(cards.service.call_tool(request)).is_err(),
            "{tool}"
        );
    }
}

#[test]
fn no_tool_approves_or_creates_a_card() {
    let world = World::new();
    world.study("ML");
    let client = world.connect(&["--space", "ML"]);
    for tool in [
        "approve_draft",
        "approve_card",
        "create_card",
        "delete_card",
        "edit_draft",
    ] {
        let request = rmcp::model::CallToolRequestParams::new(tool);
        assert!(
            client.runtime.block_on(client.service.call_tool(request)).is_err(),
            "{tool}"
        );
    }
}

#[test]
fn lists_and_bodies_come_in_pages_within_limits() {
    let world = World::new();
    let ml = world.study("ML");
    for index in 0..120 {
        world.note(ml, &format!("Nota {index:03}"), "");
    }
    let long = world.note(ml, "Longa", &"ç".repeat(60_000));
    let client = world.connect(&["--space", "ML"]);

    let first = client.ok("list_notes", json!({}));
    assert_eq!(first["total"], 121);
    assert_eq!(first["notes"].as_array().map(Vec::len), Some(50));
    assert_eq!(first["next_offset"], 50);
    let last = client.ok("list_notes", json!({"offset": 100, "limit": 100}));
    assert_eq!(last["notes"].as_array().map(Vec::len), Some(21));
    assert_eq!(last["next_offset"], Value::Null);
    client.refused("list_notes", json!({"limit": 101}));
    client.refused("list_notes", json!({"limit": 0}));

    let page = client.ok("read_note", json!({"id": long.to_string()}));
    assert_eq!(page["total_chars"], 60_000);
    assert_eq!(page["body"].as_str().map(|body| body.chars().count()), Some(20_000));
    assert_eq!(page["next_offset"], 20_000);
    let rest = client.ok(
        "read_note",
        json!({"id": long.to_string(), "offset": 40_000, "limit": 50_000}),
    );
    assert_eq!(rest["body"].as_str().map(|body| body.chars().count()), Some(20_000));
    assert_eq!(rest["next_offset"], Value::Null);
    client.refused("read_note", json!({"id": long.to_string(), "limit": 50_001}));
}

#[test]
fn malformed_input_is_refused_without_echoing_it_or_logging_it() {
    let world = World::new();
    let ml = world.study("ML");
    let client = world.connect(&["--space", "ML"]);
    let secret = "SEGREDO-do-usuario";
    let huge = "x".repeat(100_001);
    let many: Vec<String> = (0..21).map(|n| format!("t{n}")).collect();
    let too_many: Vec<Value> = (0..101)
        .map(|_| json!({"type": "basic", "front": secret, "back": "b"}))
        .collect();

    for (tool, arguments) in [
        ("create_note", json!({"title": secret})),
        ("create_note", json!({"title": 7, "body": secret})),
        ("create_note", json!({"title": "a", "body": secret, secret: true})),
        ("create_note", json!({"title": "a", "body": huge})),
        ("create_note", json!({"title": "a", "body": "b", "tags": many})),
        ("create_note", json!({"title": format!("[{secret}]"), "body": "b"})),
        ("read_note", json!({"id": secret})),
        ("update_tool_note", json!({"id": secret, "revision": -1})),
        ("propose_cards", json!({"cards": secret})),
        ("propose_cards", json!({"cards": too_many})),
        ("list_notes", json!({"offset": -1})),
    ] {
        let refusal = client.refused(tool, arguments);
        assert!(!refusal.contains(secret), "{tool}: {refusal}");
    }
    assert_eq!(world.notes(|notes| notes.list(ml)).expect("list"), []);
    let created = client.ok("create_note", json!({"title": secret, "body": secret}));
    client.ok("read_note", json!({"id": created["id"]}));
    let log = world.log();
    assert!(!log.contains(secret), "{log}");
    assert!(log.contains("mcp.create_note"), "{log}");
    assert!(
        log.contains(&format!("note={}", created["id"].as_str().expect("id"))),
        "{log}"
    );
}

struct Raw {
    child: std::process::Child,
    output: BufReader<std::process::ChildStdout>,
}

impl Raw {
    fn start(world: &World) -> Self {
        let mut child = Command::new(SERVER)
            .args(world.arguments(&["--space", "ML"]))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("server");
        let output = BufReader::new(child.stdout.take().expect("stdout"));
        let mut raw = Self { child, output };
        raw.send(
            r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
        );
        assert_eq!(raw.receive()["id"], 0);
        raw.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        raw
    }

    fn send(&mut self, line: &str) {
        let input = self.child.stdin.as_mut().expect("stdin");
        writeln!(input, "{line}").expect("write");
        input.flush().expect("flush");
    }

    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.output.read_line(&mut line).expect("read");
        serde_json::from_str(&line).unwrap_or_else(|error| panic!("{line:?}: {error}"))
    }

    fn finish(mut self) -> (i32, String, String) {
        drop(self.child.stdin.take());
        let started = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("wait") {
                break status;
            }
            if started.elapsed() > Duration::from_secs(20) {
                let _ = self.child.kill();
                panic!("server did not stop");
            }
            thread::sleep(Duration::from_millis(10));
        };
        let (mut out, mut error) = (String::new(), String::new());
        self.output.read_to_string(&mut out).expect("rest");
        let stderr = self.child.stderr.as_mut().expect("stderr");
        stderr.read_to_string(&mut error).expect("stderr");
        (status.code().unwrap_or(-1), out, error)
    }
}

fn call(id: u32, tool: &str, arguments: &Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": tool, "arguments": arguments}})
        .to_string()
}

#[test]
fn broken_lines_on_stdin_do_not_stop_the_server_and_stdout_is_only_protocol() {
    let world = World::new();
    world.study("ML");
    let mut raw = Raw::start(&world);

    raw.send("isto não é JSON");
    raw.send("{\"jsonrpc\":");
    raw.send(&"x".repeat(2 * 1024 * 1024));
    raw.send(&call(1, "list_notes", &json!({})));

    assert_eq!(raw.receive()["id"], 1);
    let (code, rest, stderr) = raw.finish();
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(rest, "");
    assert!(!stderr.contains("JSON"), "{stderr}");
    let log = world.log();
    assert!(!log.contains("app.panic"), "{log}");
}

#[test]
fn a_client_that_leaves_in_the_middle_stops_the_server_without_partial_writes() {
    let world = World::new();
    let ml = world.study("ML");
    let mut raw = Raw::start(&world);
    let body = "linha\n".repeat(2_000);
    for id in 1..=20 {
        raw.send(&call(
            id,
            "create_note",
            &json!({"title": format!("N{id}"), "body": body}),
        ));
    }
    let half = call(21, "create_note", &json!({"title": "metade", "body": body}));
    let input = raw.child.stdin.as_mut().expect("stdin");
    input.write_all(&half.as_bytes()[..half.len() / 2]).expect("half");

    let (_, _, stderr) = raw.finish();

    assert!(!stderr.contains("panic"), "{stderr}");
    let log = world.log();
    assert!(!log.contains("app.panic"), "{log}");
    let written = world.notes(|notes| notes.list(ml)).expect("list");
    assert!(written.len() <= 20);
    for summary in written {
        assert_ne!(summary.title.as_str(), "metade");
        assert_eq!(world.read(summary.id).body.as_str(), body);
    }
    Database::open(&world.layout.data.database()).expect("intact");
}

#[test]
fn a_database_of_another_version_is_refused_at_start_and_during_use() {
    let world = World::new();
    world.study("ML");
    let client = world.connect(&["--space", "ML"]);
    client.ok("list_notes", json!({}));
    let raw = rusqlite::Connection::open(world.layout.data.database()).expect("raw");
    let version: i64 = raw
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("version");

    for (found, guidance) in [(version + 1, "atualize o programa"), (version - 1, "abra o app")] {
        raw.pragma_update(None, "user_version", found).expect("version");
        for connection in [&client, &world.connect(&["--space", "ML"])] {
            let refusal = connection.refused("create_note", json!({"title": "t", "body": "b"}));
            assert!(refusal.contains(guidance), "{refusal}");
        }
        let found_after: i64 = raw
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("version");
        assert_eq!(found_after, found);
    }
    raw.pragma_update(None, "user_version", version).expect("version");
    client.ok("list_notes", json!({}));
}

#[test]
fn the_server_neither_creates_a_database_nor_settles_a_pending_restore() {
    let folder = tempfile::tempdir().expect("folder");
    let home = folder.path().to_str().expect("path");
    let client = support::connect(&["--home", home, "--space", "ML"], &[]);
    let refusal = client.refused("list_notes", json!({}));
    assert!(refusal.contains("abra o app"), "{refusal}");
    assert!(!folder.path().join("data").exists());

    let world = World::new();
    world.study("ML");
    let journal = world.layout.root.join("restore.journal");
    let scratch = world.layout.data.scratch();
    std::fs::write(&journal, "restore").expect("journal");
    std::fs::create_dir_all(&scratch).expect("scratch");
    let client = world.connect(&["--space", "ML"]);
    let refusal = client.refused("list_notes", json!({}));
    assert!(refusal.contains("restauração"), "{refusal}");
    assert!(journal.exists() && scratch.exists());
}

#[test]
fn the_data_folder_can_be_exchanged_between_two_calls() {
    let world = World::new();
    world.study("ML");
    let client = world.connect(&["--space", "ML"]);
    client.ok("list_notes", json!({}));
    let data = world.layout.data.data();
    let moved = world.layout.root.join("movido");
    drop(world.database);

    std::fs::rename(&data, &moved).expect("nothing holds the folder");
    client.refused("list_notes", json!({}));
    std::fs::rename(&moved, &data).expect("back");

    client.ok("list_notes", json!({}));
}

#[test]
fn escritas_simultaneas() {
    let world = World::new();
    let ml = world.study("ML");
    let edited = world.note(ml, "Em edição", "0");
    let origin = world.note(ml, "Origem", "texto");
    let client = world.connect(&["--space", "ML"]);
    let done = AtomicBool::new(false);
    let started = AtomicBool::new(false);

    let saved = thread::scope(|scope| {
        let app = scope.spawn(|| {
            let mut revision = 1;
            while !done.load(Ordering::SeqCst) {
                let body = revision.to_string();
                let edit = NoteEdit {
                    body: Some(&body),
                    ..NoteEdit::default()
                };
                let note = world.notes(|notes| notes.save(edited, revision, edit)).expect("save");
                revision = note.revision;
                started.store(true, Ordering::SeqCst);
            }
            revision
        });
        while !started.load(Ordering::SeqCst) {
            thread::yield_now();
        }
        for index in 0..40 {
            let card = basic(&format!("Pergunta {index}?"), "resposta", &source(origin));
            let answer = client.ok("propose_cards", json!({"cards": [card]}));
            assert_eq!(answer["accepted"].as_array().map(Vec::len), Some(1));
        }
        done.store(true, Ordering::SeqCst);
        app.join().expect("app")
    });

    assert!(saved > 2);
    assert_eq!(world.read(edited).body.as_str(), (saved - 1).to_string());
    assert_eq!(drafts(&world, ml).len(), 40);
}

#[test]
fn an_unknown_argument_or_profile_stops_the_server_before_any_access() {
    let world = World::new();
    for arguments in [
        vec!["--profile", "tudo"],
        vec!["--space"],
        vec!["--qualquer"],
        vec!["--task", "--space", "ML"],
        vec!["--task", "--space", "ML", "--profile", "cards"],
    ] {
        let output = Command::new(SERVER)
            .args(world.arguments(&arguments))
            .env_remove("RSB_TASK")
            .stdin(Stdio::null())
            .output()
            .expect("run");
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
}

#[test]
fn the_server_works_over_a_database_that_holds_a_brain_index() {
    let world = World::new();
    let ml = world.study("ML");
    let note = world.note(ml, "Média", "soma dividida");
    let source = SourceRef::note(note);
    let chunk = Chunk {
        id: ChunkId::from(world.ids.next_id()),
        space: ml,
        source: source.clone(),
        hash: Sha256::from_bytes([1; 32]),
        title: "Média".to_owned(),
        headings: Vec::new(),
        body: "soma dividida".to_owned(),
    };
    world.database.brain().replace(ml, &source, &[chunk]).expect("index");

    let client = world.connect(&["--space", "ML"]);

    assert_eq!(client.ok("list_notes", json!({}))["total"], 1);
    client.ok("read_note", json!({"id": note.to_string()}));
}

// The vectors of the double the server loads in place of the model: what counts is how many "z" a text has.
struct Zees;

impl Embedder for Zees {
    fn installed(&self) -> Option<Model> {
        Some(zees())
    }

    fn embed(&self, _: &Model, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        let vector = |text: &String| vec![1.0, text.matches('z').count() as f32];
        Ok(texts.iter().map(vector).collect())
    }

    fn release(&self) {}

    fn retire(&self, _: &Model) {}
}

fn zees() -> Model {
    Model {
        name: ModelName("zees".to_owned()),
        dimensions: 2,
    }
}

fn with_double(world: &World, folder: &std::path::Path, spaces: &[&str]) -> Client {
    std::fs::write(folder.join("installed"), "zees").expect("installed");
    let environment = [("BRAIN_TEST_EMBEDDER", folder.display().to_string())];
    connect(&world.arguments(spaces), &environment)
}

fn indexed(world: &World, space: SpaceId, title: &str, body: &str) -> ChunkId {
    let index = world.database.brain();
    let source = SourceRef::note(world.note(space, title, body));
    let chunk = Chunk {
        id: ChunkId::from(world.ids.next_id()),
        space,
        source: source.clone(),
        hash: Sha256::from_bytes([1; 32]),
        title: title.to_owned(),
        headings: vec!["Parte".to_owned()],
        body: body.to_owned(),
    };
    index
        .replace(space, &source, std::slice::from_ref(&chunk))
        .expect("chunk");
    index.register_model(&zees()).expect("model");
    let vector = Zees.embed(&zees(), &[body.to_owned()]).expect("vector").remove(0);
    let id = chunk.id;
    index
        .store_vectors(space, &zees().name, &[(chunk, vector)])
        .expect("vector");
    id
}

fn ids_of(results: &Value) -> Vec<String> {
    let results = results["results"].as_array().expect("results");
    results
        .iter()
        .map(|one| one["id"].as_str().expect("id").to_owned())
        .collect()
}

fn brain_of_three_spaces(world: &World) -> SpaceId {
    let ml = world.study("ML");
    let stats = world.study("Estatística");
    let french = world.study("Francês");
    world.link(ml, stats);
    indexed(world, ml, "Palavras", "alfa alfa alfa");
    indexed(world, ml, "Sentido", "zz gama");
    indexed(world, ml, "Mistura", "alfa zzzzzzzz");
    indexed(world, stats, "Ligada", "zzz delta");
    indexed(world, french, "Alheia", "alfa zz");
    world.database.brain().activate_model(&zees().name).expect("active");
    ml
}

// What the search screen calls, over the same data and the same vectors.
fn on_screen(world: &World, space: SpaceId, question: &str, by_meaning: bool) -> Vec<String> {
    let log = FileLog::new(world.layout.logs.clone(), 1 << 20, 2);
    let services = compose(&world.layout, log).unwrap_or_else(|failure| panic!("{}", failure.message));
    let mut assistant = services.assistant.clone();
    assistant.embedder = Arc::new(Zees);
    let scope = services.spaces().search_scope(space).expect("scope");
    let found = if by_meaning {
        assistant
            .find_meaning(&scope, question)
            .expect("search")
            .expect("meaning")
    } else {
        assistant.find_words(&scope, question).expect("search")
    };
    found.iter().map(|found| found.chunk.id.to_string()).collect()
}

#[test]
fn buscar_com_origem() {
    let world = World::new();
    let ml = brain_of_three_spaces(&world);
    let folder = tempfile::tempdir().expect("double");
    let client = with_double(&world, folder.path(), &["--space", "ML"]);

    let found = client.ok("search_brain", json!({"question": "alfa zz"}));

    let expected = on_screen(&world, ml, "alfa zz", true);
    assert_eq!(expected.len(), 4);
    assert_ne!(expected, on_screen(&world, ml, "alfa zz", false));
    assert_eq!(ids_of(&found), expected);
    assert_eq!(found["by_meaning"], true);
    assert_eq!(found["reason"], Value::Null);
    for one in found["results"].as_array().expect("results") {
        let title = one["title"].as_str().expect("title");
        let space = if title == "Ligada" { "Estatística" } else { "ML" };
        assert_eq!(one["space"]["name"], space);
        assert!(one["space"]["id"].is_string());
        assert!(one["source"].as_str().expect("source").starts_with("note:"));
        assert_eq!(one["headings"], json!(["Parte"]));
        assert!(one["text"].as_str().is_some_and(|text| !text.is_empty()));
    }
    let log = world.log();
    assert!(log.contains("mcp.search_brain"), "{log}");
    assert!(!log.contains("alfa"), "{log}");
}

#[test]
fn without_the_model_search_brain_answers_by_words_and_says_why() {
    let world = World::new();
    let ml = brain_of_three_spaces(&world);
    let client = world.connect(&["--space", "ML"]);

    let found = client.ok("search_brain", json!({"question": "alfa zz"}));

    assert_eq!(ids_of(&found), on_screen(&world, ml, "alfa zz", false));
    assert_eq!(found["by_meaning"], false);
    let reason = found["reason"].as_str().expect("reason");
    assert!(reason.contains("modelo não está instalado"), "{reason}");
}

#[test]
fn search_brain_stays_inside_the_authorized_spaces() {
    let world = World::new();
    brain_of_three_spaces(&world);
    let both = world.connect(&["--space", "ML", "--space", "Francês"]);

    let unnamed = both.refused("search_brain", json!({"question": "alfa"}));
    assert!(unnamed.contains("ML") && unnamed.contains("Francês"), "{unnamed}");
    let other = both.refused("search_brain", json!({"question": "alfa", "space": "Estatística"}));
    assert!(other.contains("não autorizado"), "{other}");
    let long = both.refused("search_brain", json!({"question": "a".repeat(2_001), "space": "ML"}));
    assert!(long.contains("2000"), "{long}");
    let french = both.ok("search_brain", json!({"question": "alfa", "space": "Francês"}));
    assert_eq!(french["results"].as_array().map(Vec::len), Some(1));
}

#[test]
fn similar_cards_are_also_found_by_meaning() {
    let world = World::new();
    let ml = world.study("ML");
    let note = world.note(ml, "Capitais", "Paris.");
    let folder = tempfile::tempdir().expect("double");
    let client = with_double(&world, folder.path(), &["--space", "ML"]);
    let front = "Qual a capital da França? zzzz";
    client.ok(
        "propose_cards",
        json!({"cards": [basic(front, "Paris", &source(note))]}),
    );

    let card = json!({"type": "basic", "front": "Onde fica o governo gaulês? zzzz", "back": "x"});
    let found = client.ok("find_similar_cards", json!({ "card": card }));

    let similar = found["similar"].as_array().expect("similar");
    assert_eq!(similar.len(), 1, "{similar:?}");
    assert_eq!(similar[0]["content"]["front"], front);
}

fn book(world: &World, space: SpaceId, seed: u8, title: &str) -> Sha256 {
    let sha256 = Sha256::from_bytes([seed; 32]);
    let book = Book {
        sha256,
        size: 10,
        title: Some(Text::new(title)),
        authors: Vec::new(),
        language: None,
        cover: None,
    };
    let held = StudyBook {
        space,
        book: sha256,
        fallback_title: Text::new("arquivo"),
        position: None,
        added_at: time::OffsetDateTime::UNIX_EPOCH,
    };
    world.database.books().add(&book, &held).expect("book");
    sha256
}

fn mark(world: &World, space: SpaceId, book: Sha256, class: ClassId, place: usize, quote: &str, note: Option<&str>) {
    let cfi: Cfi = format!("epubcfi(/6/4!/4/{},/1:0,/1:9)", place * 2 + 2)
        .parse()
        .expect("cfi");
    let at = time::OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(i64::try_from(place).expect("place"));
    let annotation = Annotation {
        id: AnnotationId::from(world.ids.next_id()),
        space,
        book,
        mark: Mark::Highlight(Color::Yellow),
        anchor: Anchor::new(cfi, quote, "", "", "Capítulo 2"),
        note: note.map(Text::new),
        class: Some(class),
        created_at: at,
        updated_at: at,
        revision: 1,
    };
    world.database.books().insert_annotation(&annotation).expect("mark");
}

fn attach(world: &World, class: ClassId, note: NoteId, study: SpaceId) {
    let classes = world.database.classes();
    let mut event = classes.event(class).expect("event").expect("class");
    event.note = Some(ClassNote { note, study });
    classes.apply(&[event], &[], None).expect("save");
}

#[test]
fn ler_as_marcacoes_de_uma_aula() {
    let world = World::new();
    let ml = world.study("ML");
    let class = world.class(ml, "ML T1");
    let note = world.note(ml, "ML T1", "minhas palavras");
    attach(&world, class, note, ml);
    let (one, other) = (book(&world, ml, 1, "Livro Um"), book(&world, ml, 2, "Livro Dois"));
    mark(
        &world,
        ml,
        one,
        class,
        0,
        "o gradiente aponta a subida",
        Some("por isso o menos"),
    );
    mark(&world, ml, other, class, 1, "a convexidade garante o mínimo", None);
    let client = world.connect(&["--space", "ML"]);

    let listed = client.ok("list_classes", json!({}));
    assert_eq!(listed["total"], 1);
    assert_eq!(listed["next_offset"], Value::Null);
    let summary = &listed["classes"][0];
    assert_eq!(
        (&summary["id"], &summary["title"]),
        (&json!(class.to_string()), &json!("ML T1"))
    );
    assert_eq!((&summary["marks"], &summary["status"]), (&json!(2), &json!("active")));
    assert_eq!(summary["start"], "1970-01-01T00:00:00Z");

    let read = client.ok("read_class", json!({"id": summary["id"]}));
    assert_eq!(read["note"]["id"], note.to_string());
    assert_eq!(read["note"]["source"], source(note));
    assert_eq!((&read["total"], &read["next_offset"]), (&json!(2), &Value::Null));
    assert_eq!(
        read["marks"],
        json!([
            {
                "book": "Livro Um",
                "chapter": "Capítulo 2",
                "quote": "o gradiente aponta a subida",
                "note": "por isso o menos",
                "source": SourceRef::epub_excerpt(one, "epubcfi(/6/4!/4/2,/1:0,/1:9)".parse().expect("cfi")).to_string(),
            },
            {
                "book": "Livro Dois",
                "chapter": "Capítulo 2",
                "quote": "a convexidade garante o mínimo",
                "note": null,
                "source": SourceRef::epub_excerpt(other, "epubcfi(/6/4!/4/4,/1:0,/1:9)".parse().expect("cfi")).to_string(),
            },
        ])
    );
    let origin = &read["marks"][0]["source"];
    let card = basic(
        "Por que o sinal de menos?",
        "Porque o gradiente sobe",
        origin.as_str().expect("source"),
    );
    let answer = client.ok("propose_cards", json!({"cards": [card]}));
    assert_eq!(answer["accepted"].as_array().map(Vec::len), Some(1), "{answer}");
    let log = world.log();
    for text in ["gradiente", "menos", "ML T1", "Livro", "Capítulo"] {
        assert!(!log.contains(text), "{log}");
    }
    assert!(
        log.contains(&format!("mcp.read_class space={ml} note={note} ok")),
        "{log}"
    );
    assert!(log.contains("mcp.list_classes"), "{log}");
}

#[test]
fn aula_sem_marcacoes() {
    let world = World::new();
    let ml = world.study("ML");
    let class = world.class(ml, "ML T1");
    let note = world.note(ml, "ML T1", "");
    attach(&world, class, note, ml);
    world.notes(|notes| notes.trash(note)).expect("trash");
    let client = world.connect(&["--space", "ML"]);

    let read = client.ok("read_class", json!({"id": class.to_string()}));

    assert_eq!((&read["title"], &read["marks"]), (&json!("ML T1"), &json!([])));
    assert_eq!((&read["total"], &read["next_offset"]), (&json!(0), &Value::Null));
    assert_eq!(read["note"], Value::Null, "a nota está na lixeira");
}

#[test]
fn aula_fora_do_escopo() {
    let world = World::new();
    let ml = world.study("ML");
    let french = world.study("Francês");
    let theirs = world.class(french, "Verbos");
    let client = world.connect(&["--space", "ML"]);

    let foreign = client.refused("read_class", json!({"id": theirs.to_string()}));

    assert_eq!(foreign, client.refused("read_class", json!({"id": ml.to_string()})));
    assert_eq!(foreign, client.refused("read_class", json!({"id": "Verbos"})));
    assert!(!foreign.contains("Verbos"), "{foreign}");
    assert_eq!(client.ok("list_classes", json!({}))["classes"], json!([]));
    client.refused("list_classes", json!({"space": "Francês"}));
}

#[test]
fn muitas_marcacoes() {
    let world = World::new();
    let ml = world.study("ML");
    let class = world.class(ml, "ML T1");
    let held = book(&world, ml, 1, "Livro Um");
    for place in 0..60 {
        mark(&world, ml, held, class, place, &format!("trecho {place}"), None);
    }
    let client = world.connect(&["--space", "ML"]);
    let ask = |offset: usize| client.ok("read_class", json!({"id": class.to_string(), "offset": offset}));
    let count = |page: &Value| page["marks"].as_array().map(Vec::len);

    let first = ask(0);
    assert_eq!(
        (count(&first), &first["total"], &first["next_offset"]),
        (Some(50), &json!(60), &json!(50))
    );
    let last = ask(50);
    assert_eq!((count(&last), &last["next_offset"]), (Some(10), &Value::Null));
    assert_eq!(last["marks"][0]["quote"], "trecho 50");
    client.refused("read_class", json!({"id": class.to_string(), "limit": 101}));

    let long = world.class(ml, "ML T2");
    for place in 60..64 {
        mark(&world, ml, held, long, place, &"ç".repeat(20_000), None);
    }
    let page = client.ok("read_class", json!({"id": long.to_string()}));
    assert_eq!((count(&page), &page["next_offset"]), (Some(2), &json!(2)));
}

#[test]
fn aulas_na_geracao_de_cards() {
    let world = World::new();
    let ml = world.study("ML");
    let class = world.class(ml, "ML T1");
    let client = world.connect(&["--space", "ML", "--profile", "cards"]);

    for (tool, arguments) in [
        ("list_classes", json!({})),
        ("read_class", json!({"id": class.to_string()})),
    ] {
        assert!(!client.tools().contains(&tool.to_owned()));
        let Value::Object(arguments) = arguments else {
            panic!("arguments");
        };
        let request = rmcp::model::CallToolRequestParams::new(tool).with_arguments(arguments);
        assert!(
            client.runtime.block_on(client.service.call_tool(request)).is_err(),
            "{tool}"
        );
    }
}
