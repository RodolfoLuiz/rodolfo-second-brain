use std::sync::Arc;

use adapter_sqlite::Database;
use adapter_system::{SystemClock, UuidV7Generator};
use brain::{Authorship, GraphRepository, Node, NodeKind};
use kernel::{IdGenerator, NodeId, NoteId, RepoId, SpaceId};
use projects::{ProjectRepository, RepoLink};
use serde_json::{Value, json};
use spaces::{SpaceKind, Spaces};

use crate::books::TITLE;
use crate::cards::Seed;
use crate::harness::{App, Home, serial, wait_for};
use crate::reader::{LAST, mark_last_phrase, ml_with_novel, wait_annotations};
use crate::reading::{select, wait_on_screen, wait_opened};

fn ids() -> UuidV7Generator {
    UuidV7Generator::new(Arc::new(SystemClock))
}

fn link(home: &Home, one: SpaceId, other: SpaceId) {
    let database = Database::open(&home.database()).expect("database");
    let (repository, ids) = (database.spaces(), ids());
    Spaces::new(&repository, &ids).link(one, other).expect("link");
}

fn project(home: &Home, name: &str, remote: &str) -> SpaceId {
    let database = Database::open(&home.database()).expect("database");
    let (repository, ids) = (database.spaces(), ids());
    let space = Spaces::new(&repository, &ids)
        .create(SpaceKind::Project, name)
        .expect("project");
    let link = RepoLink {
        id: RepoId::from(ids.next_id()),
        space: space.id,
        folder: None,
        remote: Some(remote.to_owned()),
    };
    database.projects().insert_repo(&link).expect("repository");
    space.id
}

// What an extraction would have left: this version does not extract concepts.
fn concept(home: &Home, space: SpaceId, name: &str, note: NoteId) {
    let database = Database::open(&home.database()).expect("database");
    let (graph, ids) = (database.brain(), ids());
    let node = |kind, key: &str| Node {
        id: NodeId::from(ids.next_id()),
        space,
        kind,
        key: key.to_owned(),
        label: key.to_owned(),
    };
    let note = graph.put_node(&node(NodeKind::Note, &note.to_string())).expect("note");
    let concept = graph.put_node(&node(NodeKind::Concept, name)).expect("concept");
    graph.relate(space, note, concept, Authorship::Llm).expect("relation");
}

fn open_relations_of(app: &mut App, note: &str) {
    app.open_note(note);
    app.tab_to("Relações");
    app.enter();
    wait_heading(app, &format!("Relações da nota: {note}"));
}

fn wait_heading(app: &mut App, heading: &str) {
    app.wait(&format!(
        "document.querySelector('#relations h1')?.innerText === {}",
        json!(heading)
    ));
}

// One line per relation: kind, item, space, who made it, where it was written.
fn related(app: &mut App) -> Vec<String> {
    let lines = app.page.eval(
        "[...document.querySelectorAll('#related li')].map(li => ['.kind', '.name', '.space', '.authorship', \
         '.origin'].map(c => li.querySelector(c).innerText).join(' | '))",
    );
    let lines = lines.as_array().cloned().unwrap_or_default();
    let mut lines: Vec<String> = lines.iter().filter_map(Value::as_str).map(str::to_owned).collect();
    lines.sort();
    lines
}

#[test]
fn relacoes_de_uma_nota() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let (ml, stats) = (seed.study("ML"), seed.study("Estatística"));
        link(&home, ml, stats);
        seed.note(stats, "Verossimilhança", "Base.");
    }
    let mut app = App::ready(&home);
    app.open_space("ML");
    app.create_note("Atenção");
    app.back_to_space();
    app.create_note("Transformer");
    app.back_to_space();
    app.close();
    let note = home
        .text("SELECT id FROM note WHERE title = 'Transformer'")
        .expect("note");
    let attention = home.text("SELECT id FROM note WHERE title = 'Atenção'").expect("note");
    {
        let seed = Seed::days_ago(&home, 0);
        seed.change_body(note.parse().expect("id"), "Usa [[Atenção]] e [[Verossimilhança]].");
        seed.change_body(attention.parse().expect("id"), "Parte do [[Transformer]].");
    }
    let ml = home.text("SELECT id FROM space WHERE name = 'ML'").expect("space");
    concept(
        &home,
        ml.parse().expect("space"),
        "autoatenção",
        note.parse().expect("note"),
    );

    let mut app = App::ready(&home);
    app.open_space("ML");
    app.open_note("Transformer");
    app.page.eval("document.getElementById('note-tags').focus()");
    app.type_text("redes");
    app.wait_saved();
    app.back_to_space();
    open_relations_of(&mut app, "Transformer");

    assert_eq!(
        related(&mut app),
        [
            "Conceito | autoatenção | ML | extraída por LLM | conceito desta nota",
            "Nota | Atenção | ML | feita por você | ligação escrita naquela nota",
            "Nota | Atenção | ML | feita por você | ligação escrita nesta nota",
            "Nota | Verossimilhança | Estatística | feita por você | ligação escrita nesta nota",
            "Tag | #redes | ML | feita por você | tag escrita nesta nota",
        ]
    );
    app.screenshot("80-relacoes-da-nota");

    app.tab_to("#redes");
    app.enter();
    wait_heading(&mut app, "Relações da tag: #redes");
    assert_eq!(
        related(&mut app),
        ["Nota | Transformer | ML | feita por você | tem esta tag"]
    );
    app.tab_to("Transformer");
    app.enter();
    wait_heading(&mut app, "Relações da nota: Transformer");

    app.escape();
    app.wait("document.querySelector('.note-head input.title')?.value === 'Transformer'");
    app.close();
}

#[test]
fn tag_com_o_mesmo_nome_em_outro_espaco() {
    let _serial = serial();
    let home = Home::new();
    let mut app = App::ready(&home);
    for (space, note) in [("ML", "Transformer"), ("Francês", "Faire attention")] {
        app.control('1');
        app.create_space(space);
        app.open_space(space);
        app.create_note(note);
        app.page.eval("document.getElementById('note-tags').focus()");
        app.type_text("atenção");
        app.wait_saved();
        app.back_to_space();
    }

    for (space, note) in [("ML", "Transformer"), ("Francês", "Faire attention")] {
        app.control('1');
        app.open_space(space);
        open_relations_of(&mut app, note);
        app.tab_to("#atenção");
        app.enter();
        wait_heading(&mut app, "Relações da tag: #atenção");
        assert_eq!(
            related(&mut app),
            [format!("Nota | {note} | {space} | feita por você | tem esta tag")]
        );
    }
    app.close();
}

#[test]
fn conceitos_homonimos_de_espacos_distintos_continuam_separados() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let (ml, french) = (seed.study("ML"), seed.study("Francês"));
        concept(&home, ml, "atenção", seed.note(ml, "Transformer", "Pesos."));
        concept(
            &home,
            french,
            "atenção",
            seed.note(french, "Faire attention", "Cuidado."),
        );
    }
    assert_eq!(
        home.text("SELECT count(*) || ' ' || count(DISTINCT space_id) FROM graph_node WHERE kind = 'concept'"),
        Some("2 2".to_owned())
    );
    let mut app = App::ready(&home);

    for (space, note) in [("ML", "Transformer"), ("Francês", "Faire attention")] {
        app.open_space(space);
        open_relations_of(&mut app, note);
        assert_eq!(
            related(&mut app),
            [format!(
                "Conceito | atenção | {space} | extraída por LLM | conceito desta nota"
            )]
        );
        app.tab_to("atenção");
        app.enter();
        wait_heading(&mut app, "Relações do conceito: atenção");
        assert_eq!(
            related(&mut app),
            [format!(
                "Nota | {note} | {space} | extraída por LLM | nota que trata do conceito"
            )]
        );
        app.control('1');
    }
    app.close();
}

#[test]
fn relacoes_de_uma_nota_de_projeto_mostram_os_repositorios() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let space = project(&home, "leitor", "git@example.org:eu/leitor.git");
        seed.note(space, "Arquitetura", "Camadas.");
    }
    let mut app = App::ready(&home);
    app.control('2');
    app.open_space("leitor");
    open_relations_of(&mut app, "Arquitetura");

    assert_eq!(
        related(&mut app),
        [
            "Repositório | git@example.org:eu/leitor.git | leitor | feita por você | repositório ligado ao projeto \
             desta nota"
        ]
    );
    app.close();
}

#[test]
fn relacoes_de_um_livro_levam_ao_trecho_marcado() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    mark_last_phrase(&mut app);
    select(&mut app, LAST);
    app.key("u", "KeyU", 85, "u");
    wait_annotations(&home, 1);
    app.escape();
    app.wait(&format!(
        "!!document.querySelector('[aria-label=\"Relações de {TITLE}\"]')"
    ));
    app.tab_to(&format!("Relações de {TITLE}"));
    app.enter();
    wait_heading(&mut app, &format!("Relações do livro: {TITLE}"));
    assert_eq!(
        related(&mut app),
        [format!(
            "Marcação | {LAST} | ML | feita por você | feita por você neste livro"
        )]
    );

    app.tab_to(LAST);
    app.enter();
    wait_opened(&mut app);
    wait_on_screen(&app, LAST);
    let book = wait_for("the book", || home.text("SELECT title FROM book"));
    assert_eq!(book, TITLE);
    app.close();
}
