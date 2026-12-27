#![cfg(test)]

mod support;

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use adapter_llm::{ClaudeCode, ClaudeCodeConfig, locate};
use adapter_sqlite::SqliteSettings;
use adapter_system::SystemClock;
use app::CardStudies;
use cards::{DraftInbox, DraftRepository};
use kernel::{Sha256, SourceRef, SpaceId};
use serde_json::Value;
use spaces::Spaces;
use support::{SERVER, World};
use sync::{
    CancelToken, ConceptExtractor, ConceptTask, DEFAULT_PROVIDER, Effort, Excerpt, ExcerptError, ExcerptRef,
    ExcerptSource, LlmConfig, Providers, Step, TaskConfig, TaskKind, UntrustedText, Worker, WorkerPorts,
};
use testkit::build_fake_claude;

macro_rules! say {
    ($($line:tt)*) => {
        writeln!(std::io::stdout(), $($line)*).expect("stdout")
    };
}

const MODEL: &str = "claude-sonnet-5-6";
const TEXT: &str = "A evaporação do suor resfria a pele porque as moléculas mais rápidas escapam primeiro e levam \
                    energia consigo, baixando a energia média das que ficam.";
const TOOLS: [&str; 3] = [
    "mcp__rsb__find_similar_cards",
    "mcp__rsb__get_card_rules",
    "mcp__rsb__propose_cards",
];

struct Synthetic;

impl ExcerptSource for Synthetic {
    fn text(&self, _: SpaceId, _: &ExcerptRef) -> Result<Option<UntrustedText>, ExcerptError> {
        Ok(Some(UntrustedText::new(TEXT)))
    }
}

type Lines = Arc<Mutex<Vec<String>>>;

fn listen(serve: impl Fn(TcpStream) + Send + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = listener.local_addr().expect("address").port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            serve(stream);
        }
    });
    port
}

fn events(kept: Lines) -> u16 {
    listen(move |stream| {
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            kept.lock().expect("events").push(line);
        }
    })
}

fn telemetry(kept: Lines) -> u16 {
    listen(move |stream| {
        let kept = Arc::clone(&kept);
        thread::spawn(move || {
            let mut reader = BufReader::new(stream);
            loop {
                let mut length = 0;
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or(0) == 0 {
                        return;
                    }
                    let header = header.trim().to_ascii_lowercase();
                    if header.is_empty() {
                        break;
                    }
                    if let Some(value) = header.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; length];
                if reader.read_exact(&mut body).is_err() {
                    return;
                }
                kept.lock()
                    .expect("telemetry")
                    .push(String::from_utf8_lossy(&body).into_owned());
                let answer = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\n\r\n{}";
                if reader.get_mut().write_all(answer.as_bytes()).is_err() {
                    return;
                }
            }
        });
    })
}

fn request_bodies(batches: &[String]) -> Vec<String> {
    let mut bodies = Vec::new();
    for batch in batches {
        let batch: Value = serde_json::from_str(batch).unwrap_or_default();
        let records = batch["resourceLogs"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|resource| resource["scopeLogs"].as_array().into_iter().flatten())
            .flat_map(|scope| scope["logRecords"].as_array().into_iter().flatten());
        for record in records {
            let attributes = record["attributes"].as_array().cloned().unwrap_or_default();
            let of = |key: &str| {
                let found = attributes.iter().find(|one| one["key"] == key);
                found.and_then(|one| one["value"]["stringValue"].as_str())
            };
            if of("event.name") == Some("api_request_body")
                && let Some(body) = of("body")
            {
                bodies.push(body.to_owned());
            }
        }
    }
    bodies
}

fn account(executable: &PathBuf) -> Value {
    let output = Command::new(executable)
        .args(["auth", "status", "--json"])
        .env_remove("CLAUDECODE")
        .output()
        .expect("auth status");
    serde_json::from_slice(&output.stdout).unwrap_or_default()
}

struct Study {
    world: World,
    study: SpaceId,
    other: SpaceId,
    excerpt: ExcerptRef,
}

impl Study {
    fn new(neutral: &str) -> Self {
        let folder = tempfile::Builder::new()
            .prefix("dados-")
            .tempdir_in(neutral)
            .expect("folder");
        let world = World::in_folder(folder);
        let study = world.study("Física");
        let other = world.study("Outro");
        world.link(study, other);
        let note = world.note(study, "Evaporação", TEXT);
        world.note(other, "Alheia", "Conteúdo que não é da tarefa.");
        let settings = SqliteSettings::new(world.database.clone());
        let config = TaskConfig {
            model: MODEL.to_owned(),
            effort: Effort::Low,
            timeout: Duration::from_secs(180),
            ..TaskConfig::default()
        };
        LlmConfig::new(&settings)
            .set(TaskKind::CardGeneration, config)
            .expect("config");
        let excerpt = ExcerptRef {
            source: SourceRef::note(note),
            hash: Sha256::from_bytes([5; 32]),
        };
        Self {
            world,
            study,
            other,
            excerpt,
        }
    }

    fn generate(&self, provider: ClaudeCode) -> (Step, usize, usize) {
        let mut providers = Providers::default();
        providers.register_cards(DEFAULT_PROVIDER, Arc::new(provider));
        let database = &self.world.database;
        let spaces = database.spaces();
        let studies = CardStudies(Spaces::new(&spaces, self.world.ids.as_ref()));
        let (queue, inbox, origins) = (database.sync_queue(), database.drafts(), database.origins());
        let settings = SqliteSettings::new(database.clone());
        let worker = Worker::new(WorkerPorts {
            queue: &queue,
            inbox: &inbox,
            studies: &studies,
            origins: &origins,
            excerpts: &Synthetic,
            providers: &providers,
            config: LlmConfig::new(&settings),
            clock: &SystemClock,
            ids: self.world.ids.as_ref(),
            meaning: None,
        });
        let run = worker.enqueue(self.study, std::slice::from_ref(&self.excerpt));
        let run = run.expect("enqueue").expect("run");
        let step = worker.run_next(self.study, run, &CancelToken::default()).expect("step");
        let here = inbox.drafts(self.study).expect("drafts");
        for draft in &here {
            assert_eq!(draft.source(), &self.excerpt.source);
            say!("RASCUNHO {:?}", draft.content());
        }
        let elsewhere = inbox.shelf(self.other).expect("shelf").drafts.len();
        (step, here.len(), elsewhere)
    }
}

#[test]
#[ignore = "chama o Claude Code real com a assinatura do usuário (3 chamadas); rodar à mão com RSB_NEUTRAL_DIR"]
fn claude_code_real_usa_a_assinatura_e_so_as_ferramentas_de_cards() {
    let neutral = std::env::var("RSB_NEUTRAL_DIR").expect("RSB_NEUTRAL_DIR: pasta sem nome de usuário");
    let base = tempfile::Builder::new()
        .prefix("rsb-56-")
        .tempdir_in(neutral)
        .expect("base");
    let neutral = base.path().display().to_string();
    let inherited: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    let executable = std::env::var_os("RSB_REAL_CLAUDE")
        .map(PathBuf::from)
        .or_else(|| locate(&inherited))
        .expect("claude");
    let version = Command::new(&executable).arg("--version").output().expect("version");
    say!("VERSAO {}", String::from_utf8_lossy(&version.stdout).trim());
    let status = account(&executable);
    say!(
        "LOGIN loggedIn={} authMethod={} apiProvider={} plano={}",
        status["loggedIn"],
        status["authMethod"],
        status["apiProvider"],
        status["subscriptionType"]
    );
    let mut environment: Vec<(OsString, OsString)> = inherited
        .into_iter()
        .filter(|(name, _)| !name.eq_ignore_ascii_case("TEMP") && !name.eq_ignore_ascii_case("TMP"))
        .collect();
    environment.push(("TEMP".into(), neutral.clone().into()));
    environment.push(("TMP".into(), neutral.clone().into()));
    let provider = |study: &Study, executable: PathBuf, extra: Option<(OsString, OsString)>| {
        let mut environment = environment.clone();
        environment.extend(extra);
        ClaudeCode::new(ClaudeCodeConfig {
            executable: Some(executable),
            mcp_server: SERVER.into(),
            mcp_arguments: study.world.arguments(&[]),
            scratch: study.world.layout.data.scratch(),
            environment,
        })
    };

    let product = Study::new(&neutral);
    let (step, here, elsewhere) = product.generate(provider(&product, executable.clone(), None));
    say!("GERACAO {step:?} rascunhos={here} em_outro_estudo={elsewhere}");
    say!("LOG\n{}", product.world.log());
    assert!(matches!(step, Step::Completed(_)), "{step:?}");
    assert!(here > 0);
    assert_eq!(elsewhere, 0);

    let task = ConceptTask {
        space: product.study,
        excerpt: Excerpt {
            source: product.excerpt.source.clone(),
            hash: product.excerpt.hash,
            text: UntrustedText::new(TEXT),
        },
        config: TaskConfig {
            model: MODEL.to_owned(),
            effort: Effort::Low,
            ..TaskConfig::default()
        },
    };
    let concepts = provider(&product, executable.clone(), None).extract(&task, &CancelToken::default());
    say!("EXTRACAO {concepts:?}");
    assert!(concepts.is_ok_and(|concepts| !concepts.is_empty()));

    let checked = Study::new(&neutral);
    let record = tempfile::Builder::new()
        .prefix("conferencia-")
        .tempdir_in(&neutral)
        .expect("record");
    let (stream, sent): (Lines, Lines) = Default::default();
    let tee = build_fake_claude(&record.path().join("tee"));
    for (name, value) in [
        ("plan", "tee".to_owned()),
        ("real", executable.display().to_string()),
        ("events_port", events(Arc::clone(&stream)).to_string()),
        ("telemetry_port", telemetry(Arc::clone(&sent)).to_string()),
    ] {
        std::fs::write(record.path().join(name), value).expect("instructions");
    }
    let extra = ("FAKE_CLAUDE_DIR".into(), record.path().into());
    let (step, here, elsewhere) = checked.generate(provider(&checked, tee, Some(extra)));
    say!("CONFERENCIA {step:?} rascunhos={here} em_outro_estudo={elsewhere}");

    let events: Vec<Value> = stream
        .lock()
        .expect("events")
        .iter()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let init = events
        .iter()
        .find(|event| event["type"] == "system" && event["subtype"] == "init")
        .expect("init event");
    let count = |field: &str| init[field].as_array().map(Vec::len);
    let plugins: Vec<(&str, &str)> = init["plugins"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|plugin| {
            let field = |name: &str| plugin[name].as_str().unwrap_or_default();
            (field("name"), field("source"))
        })
        .collect();
    say!("PLUGINS {plugins:?}");
    say!("AGENTES {}", init["agents"]);
    let hooks = events
        .iter()
        .filter(|event| event["subtype"].as_str().is_some_and(|name| name.starts_with("hook")))
        .count();
    say!(
        "INIT apiKeySource={} permissionMode={} model={} tools={} mcp_servers={} skills={:?} plugins={:?} \
         slash_commands={:?} agents={:?} memory_paths={} hooks={hooks}",
        init["apiKeySource"],
        init["permissionMode"],
        init["model"],
        init["tools"],
        init["mcp_servers"],
        count("skills"),
        count("plugins"),
        count("slash_commands"),
        count("agents"),
        !init["memory_paths"].is_null(),
    );
    let bodies = request_bodies(&sent.lock().expect("telemetry"));
    let text = bodies.join("\n").to_lowercase();
    let holds = |needle: &str| !needle.is_empty() && text.contains(&needle.to_lowercase());
    let user = std::env::var("USERNAME").unwrap_or_default();
    let [email, organization, organization_id] =
        ["email", "orgName", "orgId"].map(|field| status[field].as_str().is_some_and(holds));
    let user_folder = holds(&format!("users\\\\{user}")) || holds(&format!("users\\\\\\\\{user}"));
    let account_email = status["email"].as_str().unwrap_or_default().to_lowercase();
    let other_email = text
        .split(|c: char| !(c.is_alphanumeric() || "@._+-".contains(c)))
        .map(|word| word.trim_matches('.'))
        .filter(|word| *word != account_email)
        .any(|word| {
            word.split_once('@')
                .is_some_and(|(name, host)| !name.is_empty() && host.contains('.'))
        });
    let (claude_md, agents_md) = (holds("claude.md"), holds("agents.md"));
    say!(
        "PEDIDOS corpos={} email_da_conta={email} secao_user_email={} nome_da_organizacao={organization} \
         id_da_organizacao={organization_id} outro_email={other_email} pasta_do_usuario={user_folder} \
         claude_md={claude_md} agents_md={agents_md}",
        bodies.len(),
        holds("# userEmail"),
    );
    for body in &bodies {
        let body: Value = serde_json::from_str(body).unwrap_or_default();
        let named: Vec<&str> = body["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        say!(
            "PEDIDO modelo={} ferramentas={named:?} chaves={:?}",
            body["model"],
            body.as_object().map(|o| o.keys().collect::<Vec<_>>())
        );
    }

    assert!(matches!(step, Step::Completed(_)), "{step:?}");
    assert_eq!(elsewhere, 0);
    assert_eq!(init["apiKeySource"], "none");
    let mut tools: Vec<&str> = init["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    tools.sort_unstable();
    assert_eq!(tools, TOOLS);
    let servers: Vec<&str> = init["mcp_servers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|server| server["name"].as_str())
        .collect();
    assert_eq!(servers, ["rsb"]);
    assert!(plugins.iter().all(|(_, source)| source.ends_with("@builtin")));
    assert_eq!((count("skills"), count("slash_commands"), hooks), (Some(0), Some(0), 0));
    assert!(!bodies.is_empty(), "nenhum corpo de pedido recebido");
    assert!(!other_email && !user_folder && !claude_md && !agents_md);
}
