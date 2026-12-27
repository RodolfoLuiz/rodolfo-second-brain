use std::fs;
use std::path::Path;

use adapter_system::FileLog;
use app::{Layout, compose};
use kernel::NoteId;
use notes::{NoteDraft, NoteEdit};
use serde_json::json;
use spaces::SpaceKind;

use crate::backup::press;
use crate::harness::{App, Home, serial};
use crate::search::{ask, open_search};

fn open_project(app: &mut App, name: &str) {
    app.control('2');
    app.wait_text("h1", "Projetos");
    app.create_space(name);
    app.open_space(name);
}

fn link(app: &mut App, folder: &str, remote: &str, expected: usize) {
    app.tab_to("Pasta do repositório");
    app.type_text(folder);
    app.tab_to("Endereço remoto");
    app.type_text(remote);
    app.enter();
    app.wait(&format!("document.querySelectorAll('#repos li').length === {expected}"));
    app.wait("document.getElementById('repo-folder').value === ''");
}

fn buttons(app: &mut App, item: usize) -> String {
    let script = format!(
        "[...document.querySelectorAll('#repos li')[{item}].querySelectorAll('button:not(:disabled)')]\
         .map(button => button.innerText).join(',')"
    );
    app.page.eval(&script).as_str().unwrap_or_default().to_owned()
}

fn choose(app: &mut App, note: &str, category: &str) {
    app.tab_to(&format!("Tipo de {note}"));
    app.page.eval(&format!(
        "{{ const s = document.activeElement; s.value = '{category}'; \
         s.dispatchEvent(new Event('change', {{ bubbles: true }})) }}"
    ));
}

fn text_of(path: &Path) -> &str {
    path.to_str().expect("unicode")
}

#[test]
fn projeto_com_varios_repositorios() {
    let _serial = serial();
    let home = Home::new();
    let code = tempfile::tempdir().expect("tempdir");
    let (one, two) = (code.path().join("leitor de código"), code.path().join("servidor"));
    for folder in [&one, &two] {
        fs::create_dir(folder).expect("folder");
    }
    let mut app = App::ready(&home);
    open_project(&mut app, "brain");

    link(&mut app, text_of(&one), "https://example.org/leitor.git", 1);
    link(
        &mut app,
        &format!("\"{}\"", text_of(&two)),
        "git@example.org:eu/servidor.git",
        2,
    );
    link(&mut app, "", "ssh://git@example.org/docs.git", 3);

    app.wait_text("#repos", "leitor de código");
    app.wait_text("#repos", "servidor");
    assert_eq!(buttons(&mut app, 0), "Abrir pasta,Abrir endereço,Desligar");
    assert_eq!(buttons(&mut app, 1), "Abrir pasta,Desligar");
    assert_eq!(buttons(&mut app, 2), "Desligar");
    app.wait_text("#repos", "git@example.org:eu/servidor.git");
    app.wait_text("#repos", "não o reconhece por pasta");
    assert!(fs::read_dir(&one).expect("untouched").next().is_none());
    app.screenshot("71-repositorios");
    app.close();
}

#[test]
fn pasta_inexistente() {
    let _serial = serial();
    let home = Home::new();
    let code = tempfile::tempdir().expect("tempdir");
    let folder = code.path().join("antigo");
    fs::create_dir(&folder).expect("folder");
    let mut app = App::ready(&home);
    open_project(&mut app, "brain");
    app.create_note("Decisões do leitor");
    app.back_to_space();
    link(&mut app, text_of(&folder), "", 1);

    fs::remove_dir(&folder).expect("remove");
    app.tab_to("Abrir pasta");
    app.enter();

    app.wait_text("#repos", "ligação quebrada");
    assert_eq!(buttons(&mut app, 0), "Desligar");
    app.wait_text("#board", "Decisões do leitor");
    app.screenshot("72-ligacao-quebrada");
    app.tab_to("Desligar");
    app.enter();
    app.wait_text("#repositories", "Nenhum repositório ligado");
    app.wait_text("#board", "Decisões do leitor");
    app.close();
}

#[test]
fn quadro_do_projeto_por_tipo_pelo_teclado() {
    let _serial = serial();
    let home = Home::new();
    let mut app = App::ready(&home);
    open_project(&mut app, "brain");
    app.create_note("Escrever o leitor");
    app.back_to_space();
    app.wait_text("#column-general", "Escrever o leitor");
    app.wait_text("#column-todo", "Nada aqui");

    choose(&mut app, "Escrever o leitor", "todo");
    app.tab_to("Mover");
    app.enter();
    app.wait_text("#column-todo", "Escrever o leitor");
    app.wait("document.activeElement?.innerText === 'Escrever o leitor'");

    choose(&mut app, "Escrever o leitor", "done");
    app.tab_to("Mover");
    app.enter();
    app.wait_text("#column-done", "Escrever o leitor");
    app.wait_text("#column-done", "Concluído em ");
    let stored = home.text("SELECT category FROM project_note WHERE done_at IS NOT NULL");
    assert_eq!(stored.as_deref(), Some("done"));
    app.control('n');
    app.create_note("Desenho das camadas");
    app.back_to_space();
    app.screenshot("70-quadro");
    app.close();
}

fn badge(app: &mut App, note: &str, state: &str) {
    app.wait(&format!(
        "[...document.querySelectorAll('#board li')].some(li => li.querySelector('button.title')?.innerText === {} \
         && li.querySelector('.brain')?.innerText === {})",
        json!(note),
        json!(state)
    ));
}

fn pick(app: &mut App, note: &str) {
    app.tab_to(&format!("Escolher {note}"));
    app.key(" ", "Space", 32, " ");
}

fn found(app: &mut App, expected: &str) {
    app.wait(&format!(
        "[...document.querySelectorAll('#search-results h2')].map(e => e.innerText).sort().join('|') === {}",
        json!(expected)
    ));
}

fn change(home: &Home, note: NoteId, body: &str) {
    let layout = Layout::new(home.path().to_owned());
    let services = compose(&layout, FileLog::new(layout.logs.clone(), 1 << 20, 2))
        .unwrap_or_else(|failure| panic!("{}", failure.message));
    let revision = services.notes().open(note).expect("open").revision;
    let edit = NoteEdit {
        body: Some(body),
        ..NoteEdit::default()
    };
    services.notes().save(note, revision, edit).expect("edit");
}

#[test]
fn quadro_grava_na_busca_so_o_que_foi_pedido() {
    let _serial = serial();
    let home = Home::new();
    let note = {
        let layout = Layout::new(home.path().to_owned());
        let services = compose(&layout, FileLog::new(layout.logs.clone(), 1 << 20, 2))
            .unwrap_or_else(|failure| panic!("{}", failure.message));
        let project = services.spaces().create(SpaceKind::Project, "brain").expect("project");
        let written = |title, body| {
            let draft = NoteDraft { title, body, tags: &[] };
            services.notes().create(project.id, draft).expect("note")
        };
        written("Arquitetura hexagonal", "As portas isolam o quasar do domínio.");
        written("Ideias soltas", "Um quasar de ideias ainda cruas.")
    };
    let mut app = App::ready(&home);
    app.control('2');
    app.wait_text("h1", "Projetos");
    app.open_space("brain");
    badge(&mut app, "Arquitetura hexagonal", "fora da busca");

    pick(&mut app, "Arquitetura hexagonal");
    press(&mut app, "Gravar escolhidas (1)");

    badge(&mut app, "Arquitetura hexagonal", "na busca");
    badge(&mut app, "Ideias soltas", "fora da busca");
    app.wait_text("#brain", "1 nota diferente do que está na busca");
    app.screenshot("73-quadro-uma-gravada");
    open_search(&mut app);
    ask(&mut app, "quasar");
    found(&mut app, "Arquitetura hexagonal");

    app.control('2');
    app.open_space("brain");
    press(&mut app, "Gravar o projeto inteiro");
    badge(&mut app, "Ideias soltas", "na busca");
    change(&home, note.id, "Um quasar reescrito.");
    app.control('2');
    app.open_space("brain");
    badge(&mut app, "Ideias soltas", "alterada desde a gravação");
    badge(&mut app, "Arquitetura hexagonal", "na busca");
    app.screenshot("74-quadro-alterada");
    app.close();
}
