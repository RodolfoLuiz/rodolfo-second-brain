use std::process::Command;

use serde_json::{Value, json};
use sync::{DEFAULT_MODEL, ProviderId, TaskConfig, TaskKind};

use crate::backup::{fill, open_backup};
use crate::cards::{Seed, assert_fits, count, wait_focus};
use crate::harness::{App, Home, serial, wait_for};
use crate::llm::{Fake, generate, open_sync};

const NOTE: &str = "O gradiente aponta para a maior subida.";

fn seeded(studies: &[&str]) -> Home {
    let home = Home::new();
    let seed = Seed::days_ago(&home, 0);
    seed.consented();
    for name in studies {
        let study = seed.study(name);
        seed.note(study, &format!("Nota de {name}"), NOTE);
    }
    home
}

fn finished(app: &mut App, waiting: usize) {
    app.wait_text("#sync-result", &format!("Rascunhos aguardando aprovação: {waiting}"));
}

fn drafts_screen(app: &mut App, study: &str) {
    let label = format!("Revisar rascunhos ({})", waiting_label(app));
    app.tab_to(&label);
    app.enter();
    app.wait_text("h1", &format!("Rascunhos de {study}"));
}

fn waiting_label(app: &mut App) -> String {
    let text = app.text("#review-drafts");
    let number = text.rsplit('(').next().unwrap_or_default();
    number.trim_end_matches(')').to_owned()
}

fn generate_and_review(app: &mut App, study: &str, waiting: usize) {
    open_sync(app, study);
    generate(app);
    finished(app, waiting);
    drafts_screen(app, study);
}

fn press(app: &mut App, label: &str) {
    app.tab_to(label);
    app.enter();
}

fn replace_field(app: &mut App, id: &str, text: &str) {
    wait_focus(app, id);
    app.control('a');
    app.type_text(text);
}

fn model_calls(fake: &Fake) -> usize {
    fake.read("model-calls").len()
}

fn model_of(fake: &Fake) -> String {
    let arguments = fake.read("args");
    let mut arguments = arguments.split('\u{1f}');
    arguments.find(|one| *one == "--model").expect("--model");
    arguments.next().expect("model").to_owned()
}

#[test]
fn aprovar_com_edicao() {
    let _serial = serial();
    let home = seeded(&["ML"]);
    let fake = Fake::ready();
    fake.proposes_cards(&["Para onde aponta o gradiente?"]);
    let mut app = fake.launch(&home);
    generate_and_review(&mut app, "ML", 1);
    app.wait_text("#draft-list", "Para onde aponta o gradiente?");
    app.wait("document.activeElement?.classList.contains('approve')");
    app.screenshot("45-rascunhos");

    press(&mut app, "Editar: Para onde aponta o gradiente?");
    replace_field(&mut app, "card-front", "Por que descer contra o gradiente?");
    app.screenshot("46-rascunho-editando");
    app.control_enter();

    app.wait_text("#draft-count", "Aguardando aprovação: 0");
    let ml = "SELECT id FROM space WHERE name = 'ML'";
    assert_eq!(
        count(&home, &format!("SELECT count(*) FROM card WHERE space_id = ({ml})")),
        1
    );
    let content = home.text("SELECT front FROM card").expect("card");
    assert!(content.contains("Por que descer contra o gradiente?"), "{content}");
    assert!(!content.contains("Para onde aponta"), "{content}");
    assert_eq!(count(&home, "SELECT count(*) FROM review_log"), 0);
    app.close();
}

#[test]
fn descartar() {
    let _serial = serial();
    let home = seeded(&["ML"]);
    let fake = Fake::ready();
    fake.proposes_cards(&["Para onde aponta o gradiente?"]);
    let mut app = fake.launch(&home);
    generate_and_review(&mut app, "ML", 1);

    press(&mut app, "Descartar: Para onde aponta o gradiente?");
    app.wait_text("#draft-count", "Aguardando aprovação: 0");
    assert_eq!(count(&home, "SELECT count(*) FROM card"), 0);
    assert_eq!(home.text("SELECT state FROM card_draft").as_deref(), Some("discarded"));

    open_sync(&mut app, "ML");
    app.wait_text("#sync-summary", "0 notas");
    assert_eq!(
        app.page.eval("document.getElementById('generate').disabled"),
        json!(true)
    );
    assert_eq!(model_calls(&fake), 1);
    assert_eq!(count(&home, "SELECT count(*) FROM card_draft"), 1);
    app.close();
}

#[test]
fn correcao_recorrente() {
    let _serial = serial();
    let home = seeded(&["Francês", "ML"]);
    let fake = Fake::ready();
    let mut app = fake.launch(&home);
    for (study, proposed, corrected) in [
        ("Francês", "Como se diz cachorro?", "Como se diz cachorro, em francês?"),
        ("ML", "O que é o passo?", "O que o passo controla na descida?"),
    ] {
        fake.proposes_cards(&[proposed]);
        generate_and_review(&mut app, study, 1);
        press(&mut app, &format!("Editar: {proposed}"));
        replace_field(&mut app, "card-front", corrected);
        app.control_enter();
        app.wait_text("#draft-count", "Aguardando aprovação: 0");
    }
    app.close();

    Seed::days_ago(&home, 0).note_in("Francês", "Gato", "Gato em francês é chat.");
    fake.proposes(&[("get_card_rules", json!({})), ("propose_cards", json!({ "cards": [] }))]);
    fake.remove("responses");
    let mut app = fake.launch(&home);
    open_sync(&mut app, "Francês");
    generate(&mut app);
    let responses = wait_for("the guidelines", || {
        Some(fake.read("responses")).filter(|text| text.lines().count() == 3)
    });
    let rules: Value = serde_json::from_str(responses.lines().nth(1).expect("rules")).expect("json");
    let rules = rules.to_string();
    assert!(rules.contains("Como se diz cachorro, em francês?"), "{rules}");
    assert!(!rules.contains("passo"), "{rules}");
    app.close();
}

#[test]
fn trocar_o_modelo() {
    let _serial = serial();
    let home = seeded(&["ML"]);
    let fake = Fake::ready();
    fake.proposes_cards(&["Para onde aponta o gradiente?"]);
    let mut app = fake.launch(&home);
    open_sync(&mut app, "ML");
    generate(&mut app);
    finished(&mut app, 1);
    assert_eq!(model_of(&fake), DEFAULT_MODEL);

    app.control('5');
    app.wait_text("#provider", "pronto");
    wait_for("the model field", || {
        app.tab();
        (app.page.eval("document.activeElement?.id") == json!("cards-model")).then_some(())
    });
    app.screenshot("47-configuracao-llm");
    app.control('a');
    app.type_text("claude-outro-modelo");
    app.enter();
    app.wait_text("main", "Configuração do provedor salva.");

    Seed::days_ago(&home, 0).note_in("ML", "Passo", "O passo controla a descida.");
    fake.proposes_cards(&["O que o passo controla?"]);
    open_sync(&mut app, "ML");
    app.wait_text("#sync-preview", "Passo");
    generate(&mut app);
    wait_for("the second generation", || (model_calls(&fake) == 2).then_some(()));
    wait_for("the second draft", || {
        (count(&home, "SELECT count(*) FROM card_draft") == 2).then_some(())
    });
    assert_eq!(model_of(&fake), "claude-outro-modelo");
    let saved = |key: &str| home.text(&format!("SELECT value FROM setting WHERE key = '{key}'"));
    let stored = home.text("SELECT group_concat(key || '=' || value, ';') FROM setting WHERE key LIKE 'llm.%'");
    let stored = stored.expect("settings");
    assert!(stored.contains("claude-outro-modelo"), "{stored}");
    assert_eq!(saved("llm.task.concept_extraction"), None, "{stored}");
    app.close();
}

#[test]
fn provedor_desconhecido() {
    let _serial = serial();
    let home = seeded(&["ML"]);
    Seed::days_ago(&home, 0).llm(
        TaskKind::CardGeneration,
        TaskConfig {
            provider: ProviderId("outro".to_owned()),
            ..TaskConfig::default()
        },
    );
    let fake = Fake::ready();
    fake.proposes_cards(&["Para onde aponta o gradiente?"]);
    let mut app = fake.launch(&home);
    app.control('5');
    app.wait_text("#llm-cards", "O provedor configurado é desconhecido: outro");
    open_sync(&mut app, "ML");
    app.wait_text(
        "main",
        "O provedor configurado é desconhecido: outro. Nada é enviado a outro provedor.",
    );
    app.wait_text("#provider", "pronto");
    app.screenshot("48-provedor-desconhecido");
    assert_eq!(
        app.page.eval("document.getElementById('generate').disabled"),
        json!(true)
    );
    assert_eq!(model_calls(&fake), 0);
    assert_eq!(count(&home, "SELECT count(*) FROM job"), 0);
    app.close();
}

#[test]
fn chave_presente_no_sistema() {
    let _serial = serial();
    let home = seeded(&["ML"]);
    let fake = Fake::ready();
    fake.proposes_cards(&["Para onde aponta o gradiente?"]);
    let mut app = fake.launch_with(&home, &[("ANTHROPIC_API_KEY", "sk-never-used")]);
    open_sync(&mut app, "ML");
    app.wait_text("#provider", "pronto");
    generate(&mut app);
    finished(&mut app, 1);
    let environment = fake.read("env");
    assert!(environment.contains("FAKE_CLAUDE_DIR="), "{environment}");
    assert!(!environment.contains("ANTHROPIC_API_KEY"));
    assert!(!environment.contains("sk-never-used"));
    app.close();
    assert!(!home.logs().contains("sk-never-used"));
}

fn partial(shot: &str, knob: &str, call: &str, done: usize, pending: usize, reason: &str) {
    let _serial = serial();
    let home = seeded(&["ML"]);
    {
        let seed = Seed::days_ago(&home, 0);
        seed.note_in("ML", "Passo", "O passo controla a descida.");
        seed.note_in("ML", "Momento", "O momento acumula gradientes.");
    }
    let fake = Fake::ready();
    fake.proposes_cards(&["Primeira pergunta?"]);
    fake.write(knob, call);
    let mut app = fake.launch(&home);
    open_sync(&mut app, "ML");
    generate(&mut app);
    app.wait_text("#sync-result", &format!("Concluídos: {done}. Pendentes: {pending}."));
    app.wait_text("#sync-result", reason);
    app.wait_text("#unfinished", &format!("Pendentes: {pending}."));
    finished(&mut app, 1);
    app.screenshot(shot);
    let states = |state: &str| count(&home, &format!("SELECT count(*) FROM job WHERE state = '{state}'"));
    assert_eq!((states("done"), states("pending")), (done as i64, pending as i64));
    app.close();

    let calls = model_calls(&fake);
    fake.remove(knob);
    fake.proposes_cards(&["Segunda pergunta?"]);
    let mut app = fake.launch(&home);
    open_sync(&mut app, "ML");
    app.wait_text("#unfinished", &format!("Concluídos: {done}. Pendentes: {pending}."));
    app.wait_text("#review-drafts", "(1)");
    app.wait_text("#sync-summary", "0 notas");
    assert_eq!(app.text("#sync-preview"), "", "queued work is offered only by resuming");
    press(&mut app, "Retomar os pendentes");
    app.wait_text(
        "#sync-result",
        &format!("Concluídos: {}. Pendentes: 0.", done + pending),
    );
    app.wait("document.getElementById('unfinished') === null");
    assert_eq!(model_calls(&fake), calls + pending);
    assert_eq!(states("done"), (done + pending) as i64);
    app.close();
}

#[test]
fn sem_cota() {
    partial("49-sem-cota", "fail_from", "2", 1, 2, "A cota do provedor acabou.");
}

#[test]
fn sync_parcial() {
    partial("50-sync-parcial", "fail_at", "2", 2, 1, "resposta ilegível");
}

fn running_generation(app: &mut App, fake: &Fake) {
    open_sync(app, "ML");
    generate(app);
    app.wait_text("#sync-progress", "Gerando cards");
    wait_for("the proposal", || fake.exists("responses").then_some(()));
}

#[test]
fn escrever_durante_um_sync() {
    let _serial = serial();
    let home = seeded(&["ML"]);
    let fake = Fake::ready();
    fake.proposes_cards(&["Para onde aponta o gradiente?"]);
    fake.write("wait", "");
    let mut app = fake.launch(&home);
    running_generation(&mut app, &fake);
    app.screenshot("51-sync-andamento");

    app.control('1');
    app.open_space("ML");
    app.create_note("Durante");
    app.type_text("Escrito com o Sync rodando.");
    wait_for("the note on disk", || {
        let body = home.text("SELECT body FROM note WHERE title = 'Durante'")?;
        (body == "Escrito com o Sync rodando.").then_some(())
    });
    app.wait_saved();
    assert_eq!(home.text("SELECT state FROM job").as_deref(), Some("running"));

    fake.write("release", "");
    wait_for("the task to finish", || {
        (home.text("SELECT state FROM job")? == "done").then_some(())
    });
    open_sync(&mut app, "ML");
    finished(&mut app, 1);
    app.close();
}

fn nothing_partial_then_resume(app: &mut App, home: &Home, fake: &Fake) {
    open_sync(app, "ML");
    app.wait_text("#unfinished", "Pendentes: 1.");
    app.wait_text("#review-drafts", "(0)");
    fake.remove("wait");
    fake.remove("release");
    press(app, "Retomar os pendentes");
    finished(app, 1);
    assert_eq!(count(home, "SELECT count(*) FROM card_draft"), 1);
}

#[test]
fn fechar_durante_uma_tarefa() {
    let _serial = serial();
    let home = seeded(&["ML"]);
    let fake = Fake::ready();
    fake.proposes_cards(&["Para onde aponta o gradiente?"]);
    fake.write("wait", "");
    let mut app = fake.launch(&home);
    running_generation(&mut app, &fake);
    let started = std::time::Instant::now();
    app.close();
    assert!(
        started.elapsed().as_secs() < 10,
        "the fake model only gives up after 30 s"
    );
    assert_eq!(home.text("SELECT state FROM job").as_deref(), Some("pending"));
    assert_eq!(count(&home, "SELECT count(*) FROM card"), 0);

    fake.remove("responses");
    let mut app = fake.launch(&home);
    assert_eq!(home.text("SELECT state FROM job").as_deref(), Some("pending"));
    nothing_partial_then_resume(&mut app, &home, &fake);
    app.close();
}

#[test]
fn matar_o_app_durante_uma_tarefa_tambem_a_deixa_pendente() {
    let _serial = serial();
    let home = seeded(&["ML"]);
    let fake = Fake::ready();
    fake.proposes_cards(&["Para onde aponta o gradiente?"]);
    fake.write("wait", "");
    let mut app = fake.launch(&home);
    running_generation(&mut app, &fake);
    let pid = app.pid();
    drop(app);
    assert_eq!(home.text("SELECT state FROM job").as_deref(), Some("running"));
    let alive = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}")])
        .output()
        .expect("tasklist");
    assert!(!String::from_utf8_lossy(&alive.stdout).contains("rodolfo-second"));

    fake.remove("responses");
    let mut app = fake.launch(&home);
    assert_eq!(home.text("SELECT state FROM job").as_deref(), Some("pending"));
    nothing_partial_then_resume(&mut app, &home, &fake);
    app.close();
}

#[test]
fn cancelar_e_gerar_de_novo() {
    let _serial = serial();
    let home = seeded(&["ML"]);
    let fake = Fake::ready();
    fake.proposes_cards(&["Para onde aponta o gradiente?"]);
    fake.write("wait", "");
    let mut app = fake.launch(&home);
    running_generation(&mut app, &fake);
    press(&mut app, "Cancelar");
    app.wait_text("#sync-result", "Cancelados: 1.");
    app.wait_text("#review-drafts", "(0)");
    app.wait_text("#sync-preview", "Nota de ML");
    assert_eq!(
        app.page.eval("document.getElementById('unfinished') === null"),
        json!(true)
    );
    assert_eq!(home.text("SELECT state FROM job").as_deref(), Some("cancelled"));

    fake.remove("wait");
    generate(&mut app);
    finished(&mut app, 1);
    assert_eq!(count(&home, "SELECT count(*) FROM card_draft"), 1);
    app.close();
}

#[test]
fn propor_cards() {
    let _serial = serial();
    let home = seeded(&["ML"]);
    let seed = Seed::days_ago(&home, 0);
    let study = seed.space_named("ML");
    let source = format!("note:{}", seed.note(study, "Origem", NOTE));
    drop(seed);
    let card = json!({ "type": "basic", "front": "Proposto por fora?", "back": "sim", "source": source });
    let request = |id: u32, method: &str, params: Value| {
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string()
    };
    let lines = [
        request(
            0,
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }),
        ),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string(),
        request(
            1,
            "tools/call",
            json!({ "name": "propose_cards", "arguments": { "cards": [card] } }),
        ),
    ];
    let mut app = App::ready(&home);
    let mut server = Command::new(env!("CARGO_BIN_EXE_rodolfo-second-brain-mcp"))
        .arg("--home")
        .arg(home.path())
        .args(["--space", &study.to_string()])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("mcp server");
    let mut input = server.stdin.take().expect("stdin");
    std::io::Write::write_all(&mut input, format!("{}\n", lines.join("\n")).as_bytes()).expect("requests");
    wait_for("the draft", || {
        (count(&home, "SELECT count(*) FROM card_draft") == 1).then_some(())
    });
    drop(input);
    server.wait().expect("server");

    app.control('1');
    app.open_space("ML");
    press(&mut app, "Rascunhos (1)");
    app.wait_text("#draft-list", "Proposto por fora?");
    app.wait_text("#draft-list", "Origem: nota “Origem”");
    assert_eq!(count(&home, "SELECT count(*) FROM card"), 0);
    app.close();
}

#[test]
fn as_telas_de_geracao_e_rascunhos_cabem_na_janela_minima() {
    let _serial = serial();
    let name = "Probabilidade e inferência estatística para aprendizado de máquina";
    let long = "Por que a estimativa de máxima verossimilhança da variância de uma normal é enviesada ".repeat(3);
    let home = seeded(&[name]);
    let fake = Fake::ready();
    fake.proposes_cards(&[long.trim()]);
    let mut app = fake.launch(&home);
    app.page.call(
        "Emulation.setDeviceMetricsOverride",
        json!({ "width": 720, "height": 480, "deviceScaleFactor": 1, "mobile": false }),
    );
    open_sync(&mut app, name);
    app.wait_text("#sync-preview", "Nota de");
    assert_fits(&mut app, "preview");
    app.screenshot("57-previa-minima");
    generate(&mut app);
    finished(&mut app, 1);
    drafts_screen(&mut app, name);
    assert_fits(&mut app, "drafts");
    app.screenshot("58-rascunhos-minima");
    app.control('5');
    app.wait_text("#provider", "pronto");
    assert_fits(&mut app, "settings");
    app.screenshot("59-configuracoes-minima");
    app.close();
}

fn preview_has(app: &mut App, condition: &str) {
    app.wait_frame(&format!(
        "(card => !!(card && ({condition})))(document.getElementById('card'))"
    ));
}

#[test]
fn o_rascunho_em_foco_aparece_como_na_revisao() {
    let _serial = serial();
    let home = seeded(&["ML"]);
    let image = {
        let seed = Seed::days_ago(&home, 0);
        seed.image_note(seed.space_named("ML"), 0)
    };
    let front = format!("Quanto é $a^2$? ![figura](attachment:{image})\n\n```python\nprint(1)\n```");
    let fake = Fake::ready();
    fake.proposes(&[(
        "propose_cards",
        json!({ "cards": [
            { "type": "basic", "front": front, "back": "primeira resposta" },
            { "type": "cloze", "text": "O {{c1::gradiente}} aponta a {{c2::subida}}." },
        ] }),
    )]);
    let mut app = fake.launch(&home);
    open_sync(&mut app, "ML");
    generate(&mut app);
    app.wait_text("#sync-result", "aguardando aprovação: 2");
    drafts_screen(&mut app, "ML");
    app.wait("document.activeElement?.classList.contains('approve')");

    preview_has(
        &mut app,
        "card?.querySelector('math') && card.querySelector('pre code')",
    );
    preview_has(
        &mut app,
        "[...card.querySelectorAll('img')].map(i => i.complete && i.naturalWidth).join() === '1'",
    );
    preview_has(
        &mut app,
        "card.innerText.includes('primeira resposta') && card.querySelector('hr')",
    );
    assert_eq!(
        app.page.eval("document.querySelector('main img, main math')"),
        Value::Null
    );
    app.screenshot("62-previa-do-rascunho");

    app.tab_to("Aprovar: O {{c1::gradiente}} aponta a {{c2::subida}}.");
    preview_has(
        &mut app,
        "card.innerText.includes('O [...] aponta a subida.') && card.innerText.includes('aponta a [...].') \
         && card.innerText.includes('O gradiente aponta a subida.')",
    );
    app.screenshot("63-previa-de-lacuna");

    press(&mut app, "Editar: O {{c1::gradiente}} aponta a {{c2::subida}}.");
    replace_field(&mut app, "card-text", "A {{c1::perda}} diminui.");
    preview_has(&mut app, "card.innerText.includes('A [...] diminui.')");
    app.control_enter();
    app.wait_text("#draft-count", "Aguardando aprovação: 1");
    preview_has(&mut app, "card.innerText.includes('primeira resposta')");

    app.wait("document.activeElement?.classList.contains('approve')");
    app.enter();
    app.wait_text("#draft-count", "Aguardando aprovação: 0");
    app.wait("document.getElementById('editor-frame').hidden");
    app.control('1');
    app.open_space("ML");
    app.create_note("Depois");
    app.type_text("O editor volta.");
    app.wait_saved();
    app.close();
}

#[test]
fn restaurar_espera_a_geracao_de_cards_terminar() {
    let _serial = serial();
    let home = seeded(&["ML"]);
    let chosen = tempfile::tempdir().expect("chosen");
    let fake = Fake::ready();
    fake.proposes_cards(&["Para onde aponta o gradiente?"]);
    fake.write("wait", "");
    let mut app = fake.launch(&home);
    open_backup(&mut app);
    fill(&mut app, "backup-folder", &chosen.path().display().to_string());
    press(&mut app, "Fazer backup agora");
    app.wait_text("#backup-report", "Backup concluído em");
    app.control('1');
    app.wait("document.getElementById('spaces') !== null");
    running_generation(&mut app, &fake);

    open_backup(&mut app);
    press(&mut app, "Ver backups da pasta");
    app.wait("document.querySelector('.list button') !== null");
    app.page.eval("document.querySelector('.list button').click()");
    app.wait("document.getElementById('restore-now') !== null");
    app.page.eval("document.getElementById('restore-now').click()");
    app.wait_text("main", "espere terminar");
    assert!(!home.logs().contains("backup.restore"), "{}", home.logs());
    assert_eq!(home.text("SELECT state FROM job").as_deref(), Some("running"));

    fake.write("release", "");
    wait_for("the task to finish", || {
        (home.text("SELECT state FROM job")? == "done").then_some(())
    });
    assert_eq!(count(&home, "SELECT count(*) FROM card_draft"), 1);
    app.close();
}

#[test]
fn sem_provedor_o_sync_ainda_grava_na_busca_e_a_exclusao_definitiva_apaga() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let study = seed.study("ML");
        seed.note(study, "Gradiente", "O gradiente aponta para a maior subida.");
    }
    let mut app = App::ready(&home);
    open_sync(&mut app, "ML");
    app.wait_text("#sync-preview", "Gradiente");
    app.wait("document.getElementById('generate').disabled === true");

    app.tab_to("Gravar só na busca, sem gerar cards");
    app.enter();

    wait_for("the excerpt in the brain", || {
        (count(&home, "SELECT count(*) FROM chunk") == 1).then_some(())
    });
    app.wait_text("main", "Gravado na busca");
    assert_eq!(count(&home, "SELECT count(*) FROM job"), 0);
    app.close();

    Seed::days_ago(&home, 40).trash_note_titled("Gradiente");
    let app = App::ready(&home);
    wait_for("the purge", || {
        (count(&home, "SELECT count(*) FROM chunk") == 0).then_some(())
    });
    app.close();
}

#[test]
fn rascunhos_parecidos_no_sentido_sao_sinalizados() {
    let _serial = serial();
    let home = Home::new();
    let double = tempfile::tempdir().expect("double");
    std::fs::write(double.path().join("installed"), "zees").expect("installed");
    {
        let seed = Seed::days_ago(&home, 0);
        let ml = seed.study("ML");
        seed.note(ml, "Capitais", "Paris.");
        seed.propose(ml, "Qual a capital da França?", "Capitais");
        seed.propose(ml, "Que cidade governa o país do Louvre?", "Capitais");
        seed.propose(ml, "zzzzzzzz?", "Capitais");
    }
    let mut command = home.command();
    command.env("BRAIN_TEST_EMBEDDER", double.path());
    let mut app = App::spawn(&home, command);
    app.wait("!!document.querySelector('nav')");
    open_sync(&mut app, "ML");
    drafts_screen(&mut app, "ML");

    app.wait(
        "[...document.querySelectorAll('li.draft')].filter(e => e.innerText.includes('Muito parecido')).length === 2",
    );
    app.wait("document.querySelectorAll('li.draft').length === 3");
    app.close();
}
