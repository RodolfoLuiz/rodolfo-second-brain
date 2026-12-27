use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::{Value, json};
use tempfile::TempDir;
use testkit::build_fake_claude;

use crate::cards::{Seed, count, wait_focus};
use crate::harness::{App, Home, serial, wait_for};

pub const HELP: &str = "-p, --print --output-format --tools --restricted --disable-slash-commands --no-chrome \
                        --no-session-persistence --strict-mcp-config --permission-mode --permission-prompts \
                        --settings --system-prompt --model --effort --mcp-config --allowedTools --json-schema";
pub const SIGNED_IN: &str = r#"{"loggedIn":true,"authMethod":"claude.ai","email":"pessoa@exemplo.com"}"#;

pub fn fake_executable() -> &'static Path {
    static FAKE: OnceLock<PathBuf> = OnceLock::new();
    FAKE.get_or_init(|| build_fake_claude(&Path::new(env!("CARGO_TARGET_TMPDIR")).join("fake-claude-window")))
}

pub struct Fake {
    record: TempDir,
}

impl Fake {
    pub fn new(version: &str, auth: &str) -> Self {
        let record = tempfile::tempdir().expect("record");
        let fake = Self { record };
        for (name, text) in [("plan", "check"), ("version", version), ("help", HELP), ("auth", auth)] {
            fake.write(name, text);
        }
        fake
    }

    pub fn ready() -> Self {
        Self::new("2.1.358 (Claude Code)", SIGNED_IN)
    }

    pub fn write(&self, name: &str, text: &str) {
        fs::write(self.record.path().join(name), text).expect("instructions");
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.record.path().join(name)).unwrap_or_default()
    }

    pub fn exists(&self, name: &str) -> bool {
        self.record.path().join(name).exists()
    }

    pub fn remove(&self, name: &str) {
        let _ = fs::remove_file(self.record.path().join(name));
    }

    pub fn proposes(&self, calls: &[(&str, Value)]) {
        let lines: Vec<String> = calls
            .iter()
            .zip(1..)
            .map(|((name, arguments), id)| {
                let params = json!({ "name": name, "arguments": arguments });
                json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params }).to_string()
            })
            .collect();
        self.write("requests", &lines.join("\n"));
        self.write("plan", "mcp");
    }

    pub fn proposes_cards(&self, fronts: &[&str]) {
        let cards: Vec<Value> = fronts
            .iter()
            .map(|front| json!({ "type": "basic", "front": front, "back": "resposta" }))
            .collect();
        self.proposes(&[("propose_cards", json!({ "cards": cards }))]);
    }

    pub fn launch(&self, home: &Home) -> App {
        self.launch_with(home, &[])
    }

    pub fn launch_with(&self, home: &Home, variables: &[(&str, &str)]) -> App {
        let mut command = home.command();
        command.envs(variables.iter().copied());
        command
            .env("BRAIN_TEST_CLAUDE", fake_executable())
            .env("FAKE_CLAUDE_DIR", self.record.path());
        let mut app = App::spawn(home, command);
        app.wait("document.activeElement?.tagName === 'INPUT'");
        app
    }
}

pub fn open_sync(app: &mut App, study: &str) {
    app.control('1');
    app.open_space(study);
    app.tab_to("Gerar cards");
    app.enter();
    app.wait_text("h1", &format!("Gerar cards de {study}"));
}

pub fn generate(app: &mut App) {
    app.wait("document.getElementById('generate')?.disabled === false");
    app.tab_to("Gerar cards dos selecionados");
    app.enter();
}

fn settings_show(app: &mut App, part: &str) {
    app.control('5');
    app.wait_text("#provider", part);
}

fn other_functions_work(app: &mut App, home: &Home) {
    app.control('1');
    app.create_space("Francês");
    app.open_space("Francês");
    app.create_note("Bonjour");
    app.type_text("Salut.");
    wait_for("the note on disk", || {
        let body = home.text("SELECT body FROM note WHERE title = 'Bonjour'")?;
        (body == "Salut.").then_some(())
    });
    app.back_to_space();
    app.tab_to("Cards (0)");
    app.enter();
    wait_focus(app, "card-front");
    app.type_text("chien");
    app.tab();
    app.type_text("cachorro");
    app.control_enter();
    app.wait_text("#card-list", "chien");
    app.tab_to("Revisar (1)");
    app.enter();
    wait_focus(app, "reveal");
    app.enter();
    wait_focus(app, "rate-good");
    app.enter();
    app.wait_text("#session-done", "Nada mais para revisar");
}

fn guidance_and_nothing_else_affected(fake: Option<&Fake>, parts: &[&str], shot: &str) {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let study = seed.study("ML");
        seed.note(study, "Gradiente", "O gradiente aponta para a maior subida.");
    }
    let mut app = match fake {
        Some(fake) => fake.launch(&home),
        None => App::ready(&home),
    };
    for part in parts {
        settings_show(&mut app, part);
    }
    app.screenshot(shot);
    open_sync(&mut app, "ML");
    app.wait_text("#provider", parts[0]);
    app.wait_text("#sync-preview", "Gradiente");
    assert_eq!(
        app.page.eval("document.getElementById('generate').disabled"),
        json!(true)
    );
    app.screenshot(&format!("{shot}-sync"));
    other_functions_work(&mut app, &home);
    assert_eq!(count(&home, "SELECT count(*) FROM job"), 0);
    app.close();
}

#[test]
fn claude_code_ausente() {
    guidance_and_nothing_else_affected(None, &["não foi encontrado", "Instale-o"], "40-ausente");
}

#[test]
fn claude_code_sem_login() {
    let fake = Fake::new("2.1.358 (Claude Code)", r#"{"loggedIn":false}"#);
    guidance_and_nothing_else_affected(Some(&fake), &["não está conectado", "/login"], "41-sem-login");
    assert!(!fake.exists("stdin"));
}

#[test]
fn claude_code_incompativel() {
    let fake = Fake::new("2.0.1 (Claude Code)", SIGNED_IN);
    guidance_and_nothing_else_affected(Some(&fake), &["não é compatível", "claude update"], "42-incompativel");
    assert!(!fake.exists("stdin"));
}

#[test]
fn primeiro_uso() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let study = seed.study("ML");
        seed.note(study, "Gradiente", "O gradiente aponta para a maior subida.");
    }
    let fake = Fake::ready();
    fake.proposes_cards(&["Para onde aponta o gradiente?"]);
    let mut app = fake.launch(&home);
    open_sync(&mut app, "ML");
    app.wait_text("#provider", "pronto");
    generate(&mut app);
    for part in [
        "Claude Code",
        "texto das notas",
        "trechos marcados",
        "cards deste estudo",
        "e-mail da conta",
        "pasta de trabalho",
        &home.path().join("llm").display().to_string(),
    ] {
        app.wait_text("#consent", part);
    }
    wait_focus(&mut app, "decline-send");
    app.screenshot("43-confirmacao");
    assert!(!app.text("#consent").contains("pessoa@exemplo.com"));
    assert!(!fake.exists("stdin"));
    assert_eq!(count(&home, "SELECT count(*) FROM job"), 0);

    app.enter();
    app.wait("document.getElementById('consent') === null");
    assert!(!fake.exists("stdin"));
    assert_eq!(count(&home, "SELECT count(*) FROM job"), 0);

    generate(&mut app);
    wait_focus(&mut app, "decline-send");
    app.tab_to("Enviar e gerar");
    app.enter();
    app.wait_text("#sync-result", "Rascunhos aguardando aprovação: 1");
    app.screenshot("44-sync-concluido");
    assert!(fake.read("stdin").contains("maior subida"));
    assert!(!fake.read("env").contains("ANTHROPIC_API_KEY"));
    assert_eq!(count(&home, "SELECT count(*) FROM card_draft"), 1);
    assert_eq!(count(&home, "SELECT count(*) FROM card"), 0);
    wait_for("the scratch folder to empty", || {
        fs::read_dir(home.path().join("llm"))
            .ok()?
            .next()
            .is_none()
            .then_some(())
    });
    app.close();

    Seed::days_ago(&home, 0).note_in("ML", "Passo", "O passo controla o tamanho da descida.");
    fake.proposes_cards(&["O que o passo controla?"]);
    let mut app = fake.launch(&home);
    open_sync(&mut app, "ML");
    app.wait_text("#sync-preview", "Passo");
    generate(&mut app);
    app.wait_text("#sync-result", "Rascunhos aguardando aprovação: 1");
    assert_eq!(
        app.page.eval("document.getElementById('consent') === null"),
        json!(true)
    );
    app.close();
}
