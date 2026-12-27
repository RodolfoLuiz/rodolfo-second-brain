use serde_json::json;

use crate::cards::Seed;
use crate::harness::{App, Home, serial, wait_for};
use crate::search::{ask, open_search, written};

const SECRET: &str = "de que trata o gradiente secreto";

fn pick(app: &mut App, select: &str, label: &str) {
    app.page.eval(&format!("document.getElementById('{select}').focus()"));
    let chosen = format!("document.getElementById('{select}').selectedOptions[0].innerText");
    let started = std::time::Instant::now();
    while app.page.eval(&chosen) != json!(label) {
        assert!(started.elapsed().as_secs() < 20, "{label} cannot be chosen");
        let index = format!("document.getElementById('{select}').selectedIndex");
        let at = app.page.eval(&index).as_u64().expect("index");
        let wanted = format!(
            "[...document.getElementById('{select}').options].findIndex(o => o.innerText === {})",
            json!(label)
        );
        let wanted = app.page.eval(&wanted).as_u64().expect("wanted");
        let (key, code) = if wanted > at {
            ("ArrowDown", 40)
        } else {
            ("ArrowUp", 38)
        };
        app.key(key, key, code, "");
    }
}

fn open_evaluation(app: &mut App) {
    open_search(app);
    app.tab_to("Avaliação da busca");
    app.enter();
    app.wait("document.getElementById('evaluation') !== null");
}

fn register(app: &mut App, question: &str, language: &str, study: &str, answer: &str) {
    app.page.eval("document.getElementById('eval-question').focus()");
    app.page.eval("document.activeElement.select()");
    app.type_text(question);
    pick(app, "eval-language", language);
    pick(app, "eval-space", study);
    let label = format!("Resposta certa: {answer}");
    app.wait(&format!(
        "!!document.querySelector('[aria-label=' + JSON.stringify({}) + ']')",
        json!(label)
    ));
    let before = count(app);
    app.tab_to(&label);
    app.key(" ", "Space", 32, " ");
    app.tab_to("Guardar pergunta");
    app.enter();
    app.wait(&format!(
        "document.querySelectorAll('#eval-questions li').length === {}",
        before + 1
    ));
}

fn count(app: &mut App) -> u64 {
    let questions = app.page.eval("document.querySelectorAll('#eval-questions li').length");
    questions.as_u64().expect("count")
}

fn report(app: &mut App) -> Vec<Vec<String>> {
    let rows = app.page.eval(
        "[...document.querySelectorAll('#eval-report tbody tr')].map(r => [...r.cells].map(c => c.innerText.trim()))",
    );
    serde_json::from_value::<Vec<Vec<String>>>(rows).expect("rows")
}

fn evaluate(app: &mut App) {
    app.tab_to("Avaliar");
    app.enter();
}

fn contents(home: &Home) {
    let seed = Seed::days_ago(home, 0);
    let ml = seed.study("ML");
    written(home, &seed, ml, "Gradiente", "O gradiente aponta a subida mais forte.");
    written(home, &seed, ml, "Conversa", "de que de que de que de que o que o que");
    written(home, &seed, ml, "Descent", "Gradient descent walks downhill.");
    for (title, body) in [("Um", "kernel"), ("Dois", "margem"), ("Três", "entropia")] {
        written(home, &seed, ml, title, body);
    }
}

#[test]
fn comparar_configuracoes() {
    let _serial = serial();
    let home = Home::new();
    contents(&home);
    let mut app = App::ready(&home);
    open_evaluation(&mut app);
    register(&mut app, SECRET, "Português", "ML", "nota “Gradiente”");
    register(&mut app, "gradient descent", "Inglês", "ML", "nota “Descent”");
    app.wait_text("#eval-count", "2 perguntas: 1 em português, 1 em inglês, 0 em francês");

    pick(&mut app, "eval-first", "Só palavras");
    pick(&mut app, "eval-second", "Só palavras, sem as muito comuns");
    evaluate(&mut app);
    app.wait("document.querySelectorAll('#eval-report tbody tr').length === 6");

    let rows = report(&mut app);
    let head: Vec<&str> = rows.iter().map(|row| row[0].as_str()).collect();
    assert_eq!(head, ["Geral", "Geral", "pt", "pt", "en", "en"]);
    // Columns: language, configuration, questions, recall@10, MRR, nDCG@10, p95.
    assert_eq!(rows[2][1..6], ["Só palavras", "1", "1,00", "0,50", "0,63"]);
    assert_eq!(
        rows[3][1..6],
        ["Só palavras, sem as muito comuns", "1", "1,00", "1,00", "1,00"]
    );
    assert_eq!(rows[0][2..6], ["2", "1,00", "0,75", "0,82"]);
    for row in &rows {
        assert!(row[6].ends_with(" ms"), "{row:?}");
    }
    app.wait_text("#eval-difference", "nDCG@10, segunda menos primeira: +0,18");
    app.wait_text("#eval-difference", "intervalo de 95%");
    let rule = app
        .page
        .eval("[...document.querySelectorAll('#eval-rule li')].map(li => li.innerText.replace(/\\d+ ms/, 'N ms'))");
    assert_eq!(
        rule,
        json!([
            "não atendido: ao menos 60 perguntas (há 2)",
            "não atendido: ao menos 15 perguntas por idioma (pt 1, en 1, fr 0)",
            "não atendido: ganho de nDCG@10 com o intervalo de 95% acima de zero",
            "atendido: p95 abaixo de 1,5 s (N ms)",
        ])
    );
    app.wait_text("#eval-rule-verdict", "A regra de ativação não foi atendida");
    app.screenshot("81-avaliacao");

    // A configuration that needs the model is refused without it, never measured by words alone.
    pick(&mut app, "eval-second", "Palavras e significado (atual)");
    evaluate(&mut app);
    app.wait_text("#eval-problem", "modelo não está instalado");
    app.wait("document.getElementById('eval-report') === null");
    app.close();

    // What was measured stays, dated, and a refused run is not one.
    let mut app = App::ready(&home);
    open_evaluation(&mut app);
    app.wait("document.querySelectorAll('#eval-runs details').length === 1");
    let title = app.page.eval("document.querySelector('#eval-runs summary').innerText");
    let title = title.as_str().expect("title");
    let (date, rest) = title.split_once(" — ").expect("date");
    assert_eq!(date.len(), "27/12/2026 10:00".len(), "{title}");
    assert_eq!(&date[2..3], "/", "{title}");
    assert_eq!(rest, "Só palavras × Só palavras, sem as muito comuns — 2 perguntas");
    app.tab_to(title);
    app.enter();
    app.wait("document.querySelectorAll('#eval-runs details[open] tbody tr').length === 6");
    app.close();
}

#[test]
fn conjunto_privado() {
    let _serial = serial();
    let home = Home::new();
    contents(&home);
    let mut app = App::ready(&home);
    open_search(&mut app);
    ask(&mut app, SECRET);
    app.wait("document.querySelectorAll('#search-results li').length > 0");
    // The question just asked comes filled in.
    app.tab_to("Avaliação da busca");
    app.enter();
    app.wait(&format!(
        "document.getElementById('eval-question')?.value === {}",
        json!(SECRET)
    ));
    // The right answer is picked from everything the study has, found by the search or not.
    app.wait("document.querySelectorAll('#eval-candidates li').length === 6");
    register(&mut app, SECRET, "Português", "ML", "nota “Três”");
    pick(&mut app, "eval-first", "Só palavras");
    pick(&mut app, "eval-second", "Só palavras, sem as muito comuns");
    evaluate(&mut app);
    app.wait("document.querySelectorAll('#eval-runs details').length === 1");
    app.close();

    // In the local database, and in no file or log beside it.
    assert_eq!(home.text("SELECT question FROM eval_question"), Some(SECRET.to_owned()));
    let run = home.text("SELECT configuration || metrics FROM eval_run").expect("run");
    assert!(!run.contains("secreto"), "{run}");
    assert!(!home.path().join("evaluation").exists());
    let logs = wait_for("the logs", || Some(home.logs()));
    assert!(!logs.contains("secreto"), "{logs}");

    let mut app = App::ready(&home);
    open_evaluation(&mut app);
    app.wait("document.querySelectorAll('#eval-questions li').length === 1");
    app.tab_to(&format!("Remover a pergunta: {SECRET}"));
    app.enter();
    app.wait("document.querySelectorAll('#eval-questions li').length === 0");
    app.close();
    assert_eq!(home.text("SELECT question FROM eval_question"), None);
}

#[test]
fn a_pergunta_fica_quando_a_resposta_esperada_e_apagada() {
    let _serial = serial();
    let home = Home::new();
    contents(&home);
    let mut app = App::ready(&home);
    open_evaluation(&mut app);
    register(&mut app, "gradient descent", "Inglês", "ML", "nota “Descent”");
    app.close();

    Seed::days_ago(&home, 0).trash_note_titled("Descent");

    let mut app = App::ready(&home);
    open_evaluation(&mut app);
    app.wait_text("#eval-questions", "respostas certas: 1, das quais 1 não existe mais");
    app.close();
}
