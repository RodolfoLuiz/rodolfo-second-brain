use std::sync::Arc;

use adapter_sqlite::Database;
use adapter_system::{FileLog, SystemClock, UuidV7Generator};
use app::{Layout, compose};
use cards::CardContent;
use kernel::{Cfi, Sha256, SourceRef, SpaceId};
use serde_json::{Value, json};
use spaces::Spaces;
use sync::{Brain, BrainIndex, Library};

use crate::books::TITLE;
use crate::cards::Seed;
use crate::harness::{App, Home, serial, wait_for};
use crate::llm::open_sync;
use crate::reader::{LAST, mark_last_phrase, ml_with_novel, wait_annotations};
use crate::reading::{relaunch, select, wait_on_screen, wait_opened};

// What a Sync would have left in the brain for these sources.
fn record(home: &Home, space: SpaceId, sources: &[SourceRef]) {
    let database = Database::open(&home.database()).expect("database");
    let (notes, books, index) = (database.notes(), database.books(), database.brain());
    let ids = UuidV7Generator::new(Arc::new(SystemClock));
    let brain = BrainIndex {
        index: &index,
        library: Library::new(&notes, &books),
        ids: &ids,
    };
    brain.record(space, sources).expect("recorded");
}

pub fn written(home: &Home, seed: &Seed, space: SpaceId, title: &str, body: &str) -> SourceRef {
    let source = SourceRef::note(seed.note(space, title, body));
    record(home, space, std::slice::from_ref(&source));
    source
}

fn link(home: &Home, one: SpaceId, other: SpaceId) {
    let database = Database::open(&home.database()).expect("database");
    let (repository, ids) = (database.spaces(), UuidV7Generator::new(Arc::new(SystemClock)));
    Spaces::new(&repository, &ids).link(one, other).expect("link");
}

pub fn open_search(app: &mut App) {
    app.control('4');
    app.wait("document.activeElement?.id === 'search-question'");
}

pub fn ask(app: &mut App, question: &str) {
    app.page.eval("document.getElementById('search-question').focus()");
    app.wait("document.activeElement?.id === 'search-question'");
    app.page.eval("document.activeElement.select()");
    app.type_text(question);
    app.enter();
}

fn titles(app: &mut App) -> Value {
    app.page
        .eval("[...document.querySelectorAll('#search-results h2')].map(e => e.innerText)")
}

fn wait_titles(app: &mut App, expected: &[&str]) {
    app.wait(&format!(
        "[...document.querySelectorAll('#search-results h2')].map(e => e.innerText).sort().join('|') === {}",
        json!(sorted(expected).join("|"))
    ));
}

fn sorted<'a>(titles: &[&'a str]) -> Vec<&'a str> {
    let mut titles = titles.to_vec();
    titles.sort_unstable();
    titles
}

fn open_origin_of(app: &mut App, ending: &str) {
    let find = format!(
        "[...document.querySelectorAll('#search-results button')].map(b => b.getAttribute('aria-label')).find(l => \
         l.endsWith({}))",
        json!(ending)
    );
    let label = wait_for(ending, || app.page.eval(&find).as_str().map(str::to_owned));
    app.tab_to(&label);
    app.enter();
}

#[test]
fn termo_exato() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let ml = seed.study("ML");
        for (title, body) in [
            ("Vetores", "Os vetores aproximam textos parecidos."),
            ("Modelos locais", "O BGE-M3 roda no próprio computador."),
            ("Fusão", "A fusão soma as posições das duas buscas."),
        ] {
            written(&home, &seed, ml, title, body);
        }
    }
    let mut app = App::ready(&home);
    open_search(&mut app);

    ask(&mut app, "BGE-M3");

    wait_titles(&mut app, &["Modelos locais"]);
    app.wait_text("#search-results", "O BGE-M3 roda no próprio computador.");
    app.wait_text("#search-results .space", "ML");
    app.screenshot("70-busca-por-palavras");
    open_origin_of(&mut app, "nota “Modelos locais”");
    app.wait("!document.getElementById('editor-frame').hidden");
    app.wait("document.querySelector('.note-head input.title')?.value === 'Modelos locais'");

    app.control('4');
    app.wait("document.querySelectorAll('#search-results li').length === 1");
    assert_eq!(
        app.page.eval("document.getElementById('search-question').value"),
        json!("BGE-M3")
    );
    app.close();
}

#[test]
fn espacos_ligados() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let (ml, stats, french) = (seed.study("ML"), seed.study("Estatística"), seed.study("Francês"));
        link(&home, ml, stats);
        written(&home, &seed, ml, "Descida", "O gradiente desce a perda.");
        written(
            &home,
            &seed,
            stats,
            "Verossimilhança",
            "O gradiente da verossimilhança.",
        );
        written(
            &home,
            &seed,
            french,
            "Vocabulário",
            "Le gradient, em português gradiente.",
        );
    }
    let mut app = App::ready(&home);
    open_search(&mut app);
    app.page.eval("document.getElementById('search-space').focus()");
    let chosen = "document.getElementById('search-space').selectedOptions[0].innerText";
    wait_for("ML chosen with the keyboard", || {
        if app.page.eval(chosen) == json!("ML") {
            return Some(());
        }
        app.key("ArrowDown", "ArrowDown", 40, "");
        None
    });

    ask(&mut app, "gradiente");

    wait_titles(&mut app, &["Descida", "Verossimilhança"]);
    let origins = app.page.eval(
        "[...document.querySelectorAll('#search-results li')].map(li => li.querySelector('h2').innerText + '=' + \
         li.querySelector('.space').innerText).sort()",
    );
    assert_eq!(origins, json!(["Descida=ML", "Verossimilhança=Estatística"]));
    app.screenshot("71-busca-espacos-ligados");
    app.close();
}

#[test]
fn resultado_vindo_de_livro() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    mark_last_phrase(&mut app);
    select(&mut app, LAST);
    app.key("u", "KeyU", 85, "u");
    wait_annotations(&home, 1);
    app.close();

    let cfi: Cfi = home
        .text("SELECT cfi FROM annotation")
        .expect("cfi")
        .parse()
        .expect("cfi");
    let book: Sha256 = home
        .text("SELECT book_sha256 FROM annotation")
        .expect("book")
        .parse()
        .expect("hash");
    {
        let seed = Seed::days_ago(&home, 0);
        record(&home, seed.space_named("ML"), &[SourceRef::epub_excerpt(book, cfi)]);
    }
    home.sql()
        .execute("UPDATE study_book SET position = NULL", [])
        .expect("rewind");

    let mut app = relaunch(&home);
    open_search(&mut app);
    ask(&mut app, "convexidade");
    app.wait_text("#search-results", LAST);
    app.screenshot("72-busca-trecho-de-livro");
    open_origin_of(&mut app, &format!("trecho de “{TITLE}”"));

    wait_opened(&mut app);
    wait_on_screen(&app, LAST);
    app.close();
}

#[test]
fn modelo_ausente() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let ml = seed.study("ML");
        written(&home, &seed, ml, "Descida", "O gradiente desce a perda.");
    }
    let mut app = App::ready(&home);
    open_search(&mut app);

    ask(&mut app, "gradiente");

    wait_titles(&mut app, &["Descida"]);
    app.wait_text(
        "#search-status",
        "Só por palavras: a busca por significado está indisponível porque o modelo não está instalado.",
    );
    app.screenshot("73-busca-sem-modelo");
    ask(&mut app, "inexistente");
    app.wait_text("#search-empty", "Nada encontrado.");
    app.close();
}

#[test]
fn o_significado_chega_depois_e_a_resposta_de_uma_pergunta_antiga_e_descartada() {
    let _serial = serial();
    let home = Home::new();
    let model = tempfile::tempdir().expect("model");
    let file = |name: &str, text: &str| std::fs::write(model.path().join(name), text).expect("model file");
    {
        let seed = Seed::days_ago(&home, 0);
        let ml = seed.study("ML");
        written(&home, &seed, ml, "Descida", "O gradiente desce a perda.");
        written(&home, &seed, ml, "Atenção", "A atenção pondera os tokens.");
    }
    file("installed", "teste");
    let mut command = home.command();
    command.env("BRAIN_TEST_EMBEDDER", model.path());
    let mut app = App::spawn(&home, command);
    app.wait("document.activeElement?.tagName === 'INPUT'");
    wait_for("the content indexed", || {
        let database = Database::open(&home.database()).expect("database");
        brain::ChunkIndex::active_model(&database.brain()).expect("active")
    });
    open_search(&mut app);

    file("allow", "0");
    ask(&mut app, "gradiente");
    wait_titles(&mut app, &["Descida"]);
    app.wait_text("#search-status", "Calculando o significado");
    ask(&mut app, "tokens");
    wait_titles(&mut app, &["Atenção"]);
    file("allow", "1000");
    app.wait_text("#search-status", "Busca por palavras e por significado.");
    wait_titles(&mut app, &["Atenção", "Descida"]);
    assert_eq!(titles(&mut app)[0], json!("Atenção"), "found by words and by meaning");
    app.screenshot("74-busca-por-palavras-e-significado");

    file("fail", "");
    ask(&mut app, "gradiente");
    app.wait_text("#search-status", "Só por palavras: a busca por significado falhou.");
    wait_titles(&mut app, &["Descida"]);
    app.close();
}

#[test]
fn origem_apagada_texto_mudado_e_html_de_nota_nao_quebram_a_busca() {
    let _serial = serial();
    let home = Home::new();
    let long = "palavra ".repeat(120);
    {
        let seed = Seed::days_ago(&home, 0);
        let ml = seed.study("ML");
        let markup = format!("{long}<img src=x onerror=\"window.pwned=1\"> gradiente <b>forte</b> {long}");
        written(&home, &seed, ml, "Marcação", &markup);
        written(&home, &seed, ml, "Apagada", "O gradiente que foi apagado.");
        let changed = written(&home, &seed, ml, "Mudou", "O gradiente de antes.");
        let SourceRef::Note { note } = changed else {
            panic!("a note");
        };
        seed.change_body(note, "Outro texto.");
        seed.trash_note_titled("Apagada");
    }
    let mut app = App::ready(&home);
    app.page.call(
        "Emulation.setDeviceMetricsOverride",
        json!({ "width": 720, "height": 480, "deviceScaleFactor": 1, "mobile": false }),
    );
    open_search(&mut app);

    ask(&mut app, "gradiente");

    wait_titles(&mut app, &["Apagada", "Marcação", "Mudou"]);
    app.wait_text(
        "#search-results",
        "<img src=x onerror=\"window.pwned=1\"> gradiente <b>forte</b>",
    );
    assert_eq!(
        app.page
            .eval("[document.querySelectorAll('main img, main b').length, window.pwned ?? null]"),
        json!([0, null])
    );
    app.wait(
        "[...document.querySelectorAll('#search-results li')].some(li => li.innerText.includes('origem excluída') && \
         !li.querySelector('button'))",
    );
    let overflow = app
        .page
        .eval("(p => p.scrollWidth - p.clientWidth)(document.querySelector('.page'))");
    assert_eq!(overflow, json!(0));
    app.screenshot("75-busca-janela-minima");

    open_origin_of(&mut app, "nota “Mudou”");
    app.wait("document.querySelector('.note-head input.title')?.value === 'Mudou'");
    app.close();
}

fn choose(app: &mut App, space: &str) {
    app.page.eval("document.getElementById('search-space').focus()");
    let chosen = "document.getElementById('search-space').selectedOptions[0].innerText";
    let started = std::time::Instant::now();
    while app.page.eval(chosen) != json!(space) {
        assert!(started.elapsed().as_secs() < 20, "{space} cannot be chosen");
        let index = "document.getElementById('search-space').selectedIndex";
        let at = app.page.eval(index).as_u64().expect("index");
        let wanted = format!(
            "[...document.getElementById('search-space').options].findIndex(o => o.innerText === {})",
            json!(space)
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

fn origins(app: &mut App) -> Value {
    app.page.eval(
        "[...document.querySelectorAll('#search-results li')].map(li => li.querySelector('h2').innerText + '=' + \
         li.querySelector('.space').innerText).sort()",
    )
}

#[test]
fn termo_existente_em_dois_estudos() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let (ml, french) = (seed.study("ML"), seed.study("Francês"));
        written(&home, &seed, ml, "Ajuste", "O modelo foi ajustado.");
        written(&home, &seed, french, "Frase", "Um modelo de frase.");
    }
    let mut app = App::ready(&home);
    open_search(&mut app);
    choose(&mut app, "ML");

    ask(&mut app, "modelo");

    wait_titles(&mut app, &["Ajuste"]);
    assert_eq!(origins(&mut app), json!(["Ajuste=ML"]));
    app.close();
}

#[test]
fn ligar_um_projeto_a_um_estudo() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let ml = seed.study("ML");
        let database = Database::open(&home.database()).expect("database");
        let (repository, ids) = (database.spaces(), UuidV7Generator::new(Arc::new(SystemClock)));
        let project = Spaces::new(&repository, &ids)
            .create(spaces::SpaceKind::Project, "brain")
            .expect("project");
        written(&home, &seed, ml, "Teoria", "Um índice invertido.");
        written(&home, &seed, project.id, "Código", "O índice do app.");
    }
    let mut app = App::ready(&home);
    app.control('2');
    app.wait("document.getElementById('spaces') !== null");
    app.tab_to("brain");
    app.enter();
    app.tab_to("Ligações com outros espaços (0)");
    app.enter();
    app.tab_to("Ligar");
    app.enter();
    app.wait_text("#links", "ML");

    open_search(&mut app);
    for space in ["ML", "brain"] {
        choose(&mut app, space);
        ask(&mut app, "índice");
        wait_titles(&mut app, &["Código", "Teoria"]);
        assert_eq!(origins(&mut app), json!(["Código=brain", "Teoria=ML"]), "from {space}");
    }
    app.close();
}

#[test]
fn arquivar_um_estudo() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 2);
        let (ml, stats) = (seed.study("ML"), seed.study("Estatística"));
        link(&home, ml, stats);
        written(&home, &seed, ml, "Descida", "O gradiente desce.");
        written(
            &home,
            &seed,
            stats,
            "Verossimilhança",
            "O gradiente da verossimilhança.",
        );
        let content = CardContent::Basic {
            front: "O que é um estimador?".to_owned(),
            back: "uma função dos dados".to_owned(),
        };
        seed.cards(|cards| cards.create(stats, content, None)).expect("card");
    }
    let kept = "SELECT (SELECT count(*) FROM note) || ' ' || (SELECT count(*) FROM card) || ' ' || \
                (SELECT count(*) FROM chunk)";
    let before = home.text(kept);
    let mut app = App::ready(&home);
    app.control('3');
    app.wait_text("#due", "Estatística");

    app.control('1');
    app.wait("document.getElementById('spaces') !== null");
    app.tab_to("Estatística");
    app.enter();
    app.tab_to("Renomear ou arquivar");
    app.enter();
    app.tab_to("Arquivar");
    app.enter();
    app.wait_text(".page", "Arquivados (1)");

    app.control('3');
    app.wait_text("h1", "Revisão");
    app.wait("!document.querySelector('.page').innerText.includes('Estatística')");
    open_search(&mut app);
    assert_eq!(
        app.page
            .eval("[...document.getElementById('search-space').options].map(o => o.innerText)"),
        json!(["ML"])
    );
    ask(&mut app, "gradiente");
    wait_titles(&mut app, &["Descida"]);
    assert_eq!(home.text(kept), before, "nothing is deleted");
    app.close();
}

#[test]
fn nota_criada_por_ferramenta_em_mcp_access() {
    let _serial = serial();
    let home = Home::new();
    {
        let layout = Layout::new(home.path().to_owned());
        let services = compose(&layout, FileLog::new(layout.logs.clone(), 1024, 2))
            .unwrap_or_else(|failure| panic!("{}", failure.message));
        let space = services.spaces().create(spaces::SpaceKind::Study, "ML").expect("space");
        let draft = notes::NoteDraft {
            title: "Aula de 26/12",
            body: "Resumo gerado sobre convexidade.",
            tags: &[],
        };
        services.notes().create_by_tool(space.id, draft).expect("tool note");
    }
    let mut app = App::ready(&home);
    app.open_space("ML");
    app.wait_text("#notes", "criada por ferramenta");

    open_search(&mut app);
    ask(&mut app, "convexidade");
    app.wait_text("#search-empty", "Nada encontrado.");

    open_sync(&mut app, "ML");
    app.wait_text("#sync-preview", "Aula de 26/12");
    app.tab_to("Gravar só na busca, sem gerar cards");
    app.enter();
    app.wait_text("main", "Gravado na busca");
    open_search(&mut app);
    ask(&mut app, "convexidade");
    wait_titles(&mut app, &["Aula de 26/12"]);
    app.close();
}

#[test]
fn a_lista_nao_muda_de_lugar_sob_o_foco_quando_o_significado_chega() {
    let _serial = serial();
    let home = Home::new();
    let model = tempfile::tempdir().expect("model");
    let file = |name: &str, text: &str| std::fs::write(model.path().join(name), text).expect("model file");
    {
        let seed = Seed::days_ago(&home, 0);
        let ml = seed.study("ML");
        written(&home, &seed, ml, "Longe", "gradiente gradiente gradiente zzzzzzzz");
        written(
            &home,
            &seed,
            ml,
            "Perto",
            "Um texto maior que cita o gradiente uma vez só.",
        );
        written(&home, &seed, ml, "Outra", "Nada em comum com a pergunta: zz.");
    }
    file("installed", "teste");
    let mut command = home.command();
    command.env("BRAIN_TEST_EMBEDDER", model.path());
    let mut app = App::spawn(&home, command);
    app.wait("document.activeElement?.tagName === 'INPUT'");
    wait_for("the content indexed", || {
        let database = Database::open(&home.database()).expect("database");
        brain::ChunkIndex::active_model(&database.brain()).expect("active")
    });
    open_search(&mut app);

    ask(&mut app, "gradiente");
    app.wait_text("#search-status", "Busca por palavras e por significado.");
    assert_eq!(titles(&mut app), json!(["Perto", "Longe", "Outra"]), "the fused order");

    file("allow", "0");
    ask(&mut app, "gradiente");
    app.wait_text("#search-status", "Calculando o significado");
    assert_eq!(titles(&mut app), json!(["Longe", "Perto"]), "the order by words");
    app.tab_to("Abrir a origem de Perto: nota “Perto”");
    file("allow", "1000");
    app.wait_text("#search-status", "Busca por palavras e por significado.");

    assert_eq!(titles(&mut app), json!(["Longe", "Perto", "Outra"]));
    assert_eq!(
        app.page.eval("document.activeElement.getAttribute('aria-label')"),
        json!("Abrir a origem de Perto: nota “Perto”")
    );
    app.close();
}
