use serde_json::json;

use crate::archive::{COVER_ITEM, METADATA, book_with, opf, stored, zip};
use crate::books::{AUTHOR, PHRASE, TITLE, book, novel};
use crate::harness::{App, Home, serial, wait_for};
use crate::reading::{
    count, drawn, first_visible, import, in_book, launch, open_book, open_library, passage, relaunch, select,
    study_library, wait_book, wait_drawn, wait_on_screen, wait_opened,
};
use crate::shell::window_state;

pub const LAST: &str = "A convexidade garante um mínimo global.";

pub fn ml_with_novel(home: &Home) -> App {
    let mut app = launch(home, &[("otimizacao.epub", &novel())], "");
    study_library(&mut app, "ML");
    import(&mut app);
    open_book(&mut app, TITLE);
    app
}

fn annotations(home: &Home) -> i64 {
    count(home, "SELECT count(*) FROM annotation")
}

pub fn wait_annotations(home: &Home, expected: i64) {
    wait_for("the annotations", || (annotations(home) == expected).then_some(()));
}

pub fn underline_covers(app: &App, text: &str) -> bool {
    let lines = passage(app, text);
    let marks = drawn(app);
    let Some(mark) = marks.iter().find(|one| one.style == "underline") else {
        return false;
    };
    !lines.is_empty()
        && mark.areas.len() == lines.len()
        && lines.iter().zip(&mark.areas).all(|(line, under)| {
            (line.x - under.x).abs() < 2.0
                && (line.width - under.width).abs() < 2.0
                && (line.y + line.height - under.y - under.height).abs() < 3.0
        })
}

pub fn wait_underlined(app: &App, text: &str) {
    wait_for("the underline over the phrase", || {
        underline_covers(app, text).then_some(())
    });
}

fn next_page(app: &mut App) {
    let place = |app: &App| in_book(app, "(r => [d.title, r.x, r.y])(f.getBoundingClientRect())");
    let before = place(app);
    app.key("PageDown", "PageDown", 34, "");
    wait_for("the next page", || {
        let now = place(app);
        (now.is_some() && now != before && !first_visible(app).is_empty()).then_some(())
    });
}

pub fn click_button(app: &mut App, scope: &str, label: &str) {
    let script = format!(
        "(() => {{ const b = [...document.querySelectorAll({} + ' button')].find(e => \
         (e.getAttribute('aria-label') || e.innerText).trim() === {}); b?.click(); return !!b; }})()",
        json!(scope),
        json!(label)
    );
    app.wait(&script);
}

pub fn mark_last_phrase(app: &mut App) {
    app.key("t", "KeyT", 84, "t");
    app.wait("document.getElementById('toc') !== null");
    click_button(app, "#toc", "Convergência");
    wait_opened(app);
    wait_for("the last chapter", || {
        (in_book(app, "d.body.innerText.includes('convexidade')") == Some(json!(true))).then_some(())
    });
    app.escape();
    app.wait("document.getElementById('toc') === null");
    app.key("/", "Slash", 191, "/");
    app.wait("document.activeElement?.id === 'book-search'");
    app.type_text("convexidade garante");
    app.enter();
    app.wait_text("#search-summary", "1 resultado");
    app.wait("!!document.querySelector('#hits button')");
    app.page.eval("document.querySelector('#hits button').click()");
    wait_on_screen(app, LAST);
    app.escape();
    app.wait("document.getElementById('book-search') === null");
    wait_on_screen(app, LAST);
}

#[test]
fn adicionar_um_livro() {
    let _serial = serial();
    let home = Home::new();
    let mut app = launch(&home, &[("otimizacao.epub", &novel())], "");
    study_library(&mut app, "ML");
    app.wait_text(".page", "Nenhum livro neste estudo.");
    app.screenshot("30-biblioteca-vazia");
    import(&mut app);
    app.wait_text("#import-results", "otimizacao.epub: Adicionado.");
    app.wait_text("#shelf", TITLE);
    app.wait_text("#shelf", AUTHOR);
    app.wait("document.querySelector('#shelf img.cover')?.naturalWidth === 200");
    app.screenshot("31-biblioteca");
    std::fs::rename(home.path().join("epubs"), home.path().join("movido")).expect("move");
    app.close();
    let mut app = relaunch(&home);
    open_library(&mut app, "ML");
    app.wait("document.querySelector('#shelf img.cover')?.naturalWidth === 200");
    open_book(&mut app, TITLE);
    wait_on_screen(&app, PHRASE);
    app.screenshot("32-leitura");
    app.close();
}

fn refused(files: &[(&str, &[u8])], reasons: &[&str], shot: &str) {
    let home = Home::new();
    let mut app = launch(&home, files, "");
    study_library(&mut app, "ML");
    import(&mut app);
    for reason in reasons {
        app.wait_text("#import-results", reason);
    }
    app.screenshot(shot);
    app.wait_text(".page", "Nenhum livro neste estudo.");
    assert_eq!(app.page.eval("document.querySelectorAll('#shelf li').length"), json!(0));
    assert_eq!(count(&home, "SELECT count(*) FROM book"), 0);
    assert_eq!(count(&home, "SELECT count(*) FROM study_book"), 0);
    let blobs = home.path().join("data").join("blobs");
    let kept = std::fs::read_dir(blobs).map_or(0, Iterator::count);
    assert_eq!(kept, 0, "a refused file left something behind");
    app.close();
}

#[test]
fn arquivo_invalido() {
    let _serial = serial();
    let whole = novel();
    let files: [(&str, &[u8]); 2] = [
        ("anotacoes.epub", b"apenas texto"),
        ("cortado.epub", &whole[..whole.len() / 2]),
    ];
    refused(
        &files,
        &[
            "anotacoes.epub: O arquivo não é um EPUB.",
            "cortado.epub: O EPUB está corrompido ou incompleto.",
        ],
        "33-arquivo-invalido",
    );
}

#[test]
fn livro_com_drm() {
    let _serial = serial();
    let rights = br#"<adept:rights xmlns:adept="http://ns.adobe.com/adept"/>"#;
    let protected = zip(&book_with(
        opf(METADATA, COVER_ITEM).as_bytes(),
        vec![stored("META-INF/rights.xml", rights)],
    ));
    refused(
        &[("protegido.epub", &protected)],
        &["protegido.epub: O livro é protegido por DRM (Adobe ADEPT) e não pode ser aberto."],
        "34-drm",
    );
}

#[test]
fn retomar_a_leitura() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    home.sql()
        .execute_batch(
            "CREATE TABLE test_writes (n INTEGER);
             CREATE TRIGGER test_position AFTER UPDATE OF position ON study_book
             BEGIN INSERT INTO test_writes VALUES (1); END;",
        )
        .expect("probe");
    for _ in 0..4 {
        next_page(&mut app);
    }
    let here = first_visible(&app);
    click_button(&mut app, ".reader-bar", "← Livros");
    app.wait("document.getElementById('shelf') !== null");
    let writes = count(&home, "SELECT count(*) FROM test_writes");
    assert!((1..=2).contains(&writes), "{writes} writes for four page turns");
    open_book(&mut app, TITLE);
    wait_for("the same place", || (first_visible(&app) == here).then_some(()));

    next_page(&mut app);
    let later = first_visible(&app);
    let saved = home.text("SELECT position FROM study_book");
    wait_for("the position to be written", || {
        (home.text("SELECT position FROM study_book") != saved).then_some(())
    });
    drop(app);
    let opening: String = later.chars().take(20).collect();
    let mut app = relaunch(&home);
    open_library(&mut app, "ML");
    open_book(&mut app, TITLE);
    wait_for("the same place after a kill", || {
        (first_visible(&app) == later).then_some(())
    });

    app.key("+", "Equal", 187, "+");
    app.key("+", "Equal", 187, "+");
    wait_for("the larger letters", || {
        (home.text("SELECT value FROM setting WHERE key = 'reader.text_size'")? == "120").then_some(())
    });
    wait_on_screen(&app, &opening);
    app.page.call(
        "Emulation.setDeviceMetricsOverride",
        json!({ "width": 700, "height": 560, "deviceScaleFactor": 1, "mobile": false }),
    );
    wait_on_screen(&app, &opening);
    app.screenshot("35-leitura-estreita");
    app.page.call("Emulation.clearDeviceMetricsOverride", json!({}));
    app.close();
    let mut app = relaunch(&home);
    open_library(&mut app, "ML");
    open_book(&mut app, TITLE);
    wait_on_screen(&app, &opening);
    app.close();
}

#[test]
fn anotacoes_isoladas() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    select(&mut app, PHRASE);
    app.screenshot("36-barra-de-selecao");
    app.key("u", "KeyU", 85, "u");
    wait_annotations(&home, 1);
    wait_underlined(&app, PHRASE);
    app.control('1');
    study_library(&mut app, "Estatística");
    import(&mut app);
    open_book(&mut app, TITLE);
    wait_on_screen(&app, PHRASE);
    app.key("m", "KeyM", 77, "m");
    app.wait_text("aside", "Nenhuma marcação neste livro.");
    assert!(drawn(&app).is_empty(), "a mark from another study is drawn");
    assert_eq!(annotations(&home), 1);
    app.control('1');
    open_library(&mut app, "ML");
    open_book(&mut app, TITLE);
    wait_underlined(&app, PHRASE);
    app.close();
}

#[test]
fn sublinhado_persistente() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    select(&mut app, PHRASE);
    app.key("u", "KeyU", 85, "u");
    wait_annotations(&home, 1);
    wait_underlined(&app, PHRASE);
    let before = passage(&app, PHRASE)[0];
    for _ in 0..3 {
        app.key("+", "Equal", 187, "+");
    }
    wait_for("the larger letters", || {
        (passage(&app, PHRASE).first()?.height > before.height).then_some(())
    });
    wait_underlined(&app, PHRASE);
    app.close();
    let mut app = relaunch(&home);
    open_library(&mut app, "ML");
    open_book(&mut app, TITLE);
    wait_underlined(&app, PHRASE);
    app.screenshot("37-sublinhado-com-letra-maior");
    assert_eq!(
        home.text("SELECT quote FROM annotation WHERE kind = 'underline'")
            .as_deref(),
        Some(PHRASE)
    );
    app.close();
}

#[test]
fn remover_um_sublinhado() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    select(&mut app, PHRASE);
    app.key("u", "KeyU", 85, "u");
    wait_drawn(&app, &["underline"]);
    app.key("m", "KeyM", 77, "m");
    click_button(&mut app, "#marks", "Anotar");
    app.wait("document.activeElement?.id === 'mark-note'");
    app.type_text("Lembrar da regra da cadeia.");
    wait_for("the note", || {
        (home.text("SELECT note FROM annotation")? == "Lembrar da regra da cadeia.").then_some(())
    });
    click_button(&mut app, "#marks", "Concluir");
    click_button(&mut app, "#marks", "Remover");
    app.wait_text("#confirm-remove", "apaga a marcação e a nota");
    app.screenshot("38-confirmar-remocao");
    click_button(&mut app, "#confirm-remove", "Manter");
    app.wait("document.getElementById('confirm-remove') === null");
    assert_eq!(annotations(&home), 1);
    wait_drawn(&app, &["underline"]);
    click_button(&mut app, "#marks", "Remover");
    click_button(&mut app, "#confirm-remove", "Remover as duas");
    wait_annotations(&home, 0);
    wait_drawn(&app, &[]);
    app.wait_text("aside", "Nenhuma marcação neste livro.");
    app.close();
}

#[test]
fn voltar_ao_trecho() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    mark_last_phrase(&mut app);
    select(&mut app, LAST);
    app.key("n", "KeyN", 78, "n");
    app.wait("document.activeElement?.id === 'mark-note'");
    app.type_text("Vale só para funções convexas.");
    wait_for("the note", || {
        (home.text("SELECT note FROM annotation")? == "Vale só para funções convexas.").then_some(())
    });
    app.wait_text("#note-status", "Salvo");
    app.screenshot("39-nota-no-trecho");
    app.escape();
    app.escape();
    app.wait("document.querySelector('aside') === null");
    app.key("t", "KeyT", 84, "t");
    click_button(&mut app, "#toc", "Descida do gradiente");
    wait_book(&app, "d.body.innerText.includes('gradiente aponta')");
    app.key("m", "KeyM", 77, "m");
    app.wait_text("#marks", "Vale só para funções convexas.");
    app.wait_text("#marks", "Convergência");
    click_button(&mut app, "#marks", "Ir ao trecho");
    wait_on_screen(&app, LAST);
    wait_book(&app, "d.getSelection().toString().includes('mínimo global')");
    wait_drawn(&app, &["yellow"]);
    app.screenshot("40-de-volta-ao-trecho");
    let bar = app
        .target("http://livro.localhost")
        .expect("reader")
        .eval("new Promise(done => setTimeout(() => done(document.getElementById('toolbar').checkVisibility()), 500))");
    assert_eq!(bar, serde_json::json!(false), "the selection bar covers the passage");
    app.close();
}

#[test]
fn trecho_nao_localizado() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    select(&mut app, PHRASE);
    app.key("u", "KeyU", 85, "u");
    wait_annotations(&home, 1);
    app.close();
    let wrong = "UPDATE annotation SET cfi = 'epubcfi(/6/6!/4/4,/1:0,/1:12)'";
    home.sql().execute(wrong, []).expect("moved");

    let mut app = relaunch(&home);
    open_library(&mut app, "ML");
    open_book(&mut app, TITLE);
    wait_underlined(&app, PHRASE);
    app.close();

    home.sql()
        .execute(
            "UPDATE annotation SET quote = 'Uma frase que o livro não tem.', note = 'Nota que não se perde.'",
            [],
        )
        .expect("lost");
    home.sql().execute(wrong, []).expect("moved");
    let mut app = relaunch(&home);
    open_library(&mut app, "ML");
    open_book(&mut app, TITLE);
    app.key("m", "KeyM", 77, "m");
    app.wait_text("#marks", "o trecho não foi encontrado");
    app.wait_text("#marks", "Uma frase que o livro não tem.");
    app.wait_text("#marks", "Descida do gradiente");
    app.wait_text("#marks", "Nota que não se perde.");
    assert!(drawn(&app).is_empty(), "a lost mark was guessed");
    assert!(!app.text("#marks").contains("Ir ao trecho"));
    app.screenshot("41-trecho-nao-localizado");
    assert_eq!(annotations(&home), 1);
    app.close();
}

#[test]
fn o_marcador_vale_so_para_a_pagina_marcada() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    app.key("b", "KeyB", 66, "b");
    app.wait_text("#bookmark", "Página marcada");
    next_page(&mut app);
    app.wait_text("#bookmark", "Marcar página");
    app.key("PageUp", "PageUp", 33, "");
    app.wait_text("#bookmark", "Página marcada");
    app.key("b", "KeyB", 66, "b");
    app.wait_text("#bookmark", "Marcar página");
    wait_annotations(&home, 0);
    app.close();
}

#[test]
fn a_posicao_e_a_nota_sao_gravadas_com_a_janela_minimizada() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    select(&mut app, PHRASE);
    app.key("1", "Digit1", 49, "1");
    wait_annotations(&home, 1);
    let pid = app.pid();
    window_state("$null = [W]::PostMessage($h, 0x112, 0xF020, 0)", pid);
    app.wait("document.visibilityState === 'hidden'");

    let saved = home.text("SELECT position FROM study_book");
    let mut reader = app.target("http://livro.localhost").expect("reader");
    reader.eval("document.getElementById('next').click()");
    wait_for("the position", || {
        (home.text("SELECT position FROM study_book") != saved).then_some(())
    });
    click_button(&mut app, ".reader-bar", "Marcações");
    click_button(&mut app, "#marks", "Anotar");
    app.wait("document.getElementById('mark-note') !== null");
    app.page.eval(
        "const t = document.getElementById('mark-note'); t.value = 'Escrita sem janela.'; \
         t.dispatchEvent(new Event('input', { bubbles: true }))",
    );
    wait_for("the note", || {
        (home.text("SELECT note FROM annotation")? == "Escrita sem janela.").then_some(())
    });
    window_state("$null = [W]::PostMessage($h, 0x112, 0xF060, 0)", pid);
    wait_for("the window to close", || app.exited().then_some(()));
}

#[test]
fn estudo_arquivado_abre_os_livros_so_para_leitura() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    select(&mut app, PHRASE);
    app.key("u", "KeyU", 85, "u");
    wait_annotations(&home, 1);
    app.close();
    home.sql()
        .execute("UPDATE space SET archived = 1", [])
        .expect("archive");
    let position = home.text("SELECT ifnull(position, '') FROM study_book");

    let mut app = relaunch(&home);
    app.control('1');
    app.wait_text(".page", "Arquivados (1)");
    app.page.eval("document.querySelector('.page details').open = true");
    click_button(&mut app, ".page details", "Livros");
    app.wait_text(".page", "Estudo arquivado");
    assert_eq!(
        app.page.eval("document.querySelector('.remove-book') === null"),
        json!(true)
    );
    assert_eq!(
        app.page.eval("document.getElementById('add-books') === null"),
        json!(true)
    );
    open_book(&mut app, TITLE);
    app.wait_text(".reader", "só leitura");
    wait_underlined(&app, PHRASE);
    assert_eq!(
        app.page.eval("document.getElementById('bookmark') === null"),
        json!(true)
    );
    next_page(&mut app);
    app.key("m", "KeyM", 77, "m");
    app.wait_text("#marks", "Ir ao trecho");
    assert!(!app.text("#marks").contains("Remover"));
    app.screenshot("44-estudo-arquivado");
    app.close();
    assert_eq!(home.text("SELECT ifnull(position, '') FROM study_book"), position);
    assert_eq!(annotations(&home), 1);
}

#[test]
fn busca_no_livro_lista_os_resultados() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    app.control('f');
    app.wait("document.activeElement?.id === 'book-search'");
    app.type_text("taxa de aprendizado");
    app.enter();
    app.wait_text("#search-summary", "resultado(s)");
    app.screenshot("45-busca");
    app.wait("document.querySelectorAll('#hits button').length === 62");
    app.escape();
    app.wait("document.querySelector('aside') === null");
    app.control('f');
    app.wait("document.activeElement?.id === 'book-search' && document.querySelectorAll('#hits button').length === 0");
    app.type_text("zzzz inexistente");
    app.enter();
    app.wait_text("#search-summary", "Nada encontrado.");
    app.close();
}

#[test]
fn nota_do_trecho_que_nao_grava_segura_a_saida() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    select(&mut app, PHRASE);
    app.key("1", "Digit1", 49, "1");
    wait_annotations(&home, 1);
    home.sql()
        .execute_batch(
            "CREATE TRIGGER test_disk BEFORE UPDATE OF note ON annotation
             BEGIN SELECT RAISE(ABORT, 'disk'); END;",
        )
        .expect("failure");
    app.key("m", "KeyM", 77, "m");
    click_button(&mut app, "#marks", "Anotar");
    app.wait("document.activeElement?.id === 'mark-note'");
    app.type_text("Não pode sumir.");
    app.wait_text("#note-error", "A nota não foi salva.");
    click_button(&mut app, ".reader-bar", "← Livros");
    app.wait_text("main", "O texto continua na tela.");
    app.screenshot("46-nota-nao-salva");
    click_button(&mut app, "main", "Continuar editando");
    app.ask_to_close();
    app.wait_text("main", "Fechar sem salvar");
    assert_eq!(
        app.page.eval("document.getElementById('mark-note').value"),
        json!("Não pode sumir.")
    );
    home.sql().execute_batch("DROP TRIGGER test_disk").expect("recovered");
    // The window closes on this click, so the reply has to leave before it.
    app.page.eval(
        "const again = [...document.querySelectorAll('main button')].find(b => b.innerText === 'Tentar de novo'); \
         setTimeout(() => again.click(), 300)",
    );
    wait_for("the window to close", || app.exited().then_some(()));
    assert_eq!(
        home.text("SELECT note FROM annotation").as_deref(),
        Some("Não pode sumir.")
    );
}

#[test]
fn um_resultado_da_busca_pode_ser_marcado_so_com_o_teclado() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    app.control('f');
    app.wait("document.activeElement?.id === 'book-search'");
    app.type_text("direção de maior");
    app.enter();
    app.wait_text("#search-summary", "1 resultado");
    app.tab();
    app.tab();
    app.wait("document.activeElement?.classList.contains('hit') === true");
    app.enter();
    wait_for("the selection bar", || {
        let mut reader = app.target("http://livro.localhost")?;
        let shown = reader.eval("document.getElementById('toolbar').checkVisibility()");
        (shown == json!(true)).then_some(())
    });
    app.key("3", "Digit3", 51, "3");
    wait_annotations(&home, 1);
    wait_drawn(&app, &["blue"]);
    assert_eq!(
        home.text("SELECT color || ':' || quote FROM annotation").as_deref(),
        Some("blue:direção de maior")
    );
    app.close();
}

#[test]
fn tabelas_codigo_imagens_e_formulas_cabem_na_pagina() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    app.key("t", "KeyT", 84, "t");
    app.wait("document.getElementById('toc') !== null");
    click_button(&mut app, "#toc", "Tabelas, código e fórmulas");
    wait_book(&app, "d.querySelector('table') !== null");
    app.escape();
    app.wait("document.querySelector('aside') === null");
    wait_on_screen(&app, "A tabela resume os métodos.");
    wait_book(
        &app,
        "(() => { const width = f.parentElement.parentElement.getBoundingClientRect().width; \
         return ['table', 'pre', 'img', 'math'].every(name => { const box = d.querySelector(name).getBoundingClientRect(); \
         return box.width > 0 && box.height > 0 && box.width <= width; }) && d.querySelector('img').naturalWidth === 320; })()",
    );
    app.screenshot("47-tabela-codigo-formula");
    app.close();
}

const SECOND: &str = "Segundo Livro Sintético";

fn focused(app: &mut App, label: &str) {
    app.wait(&format!(
        "(e => (e.getAttribute('aria-label') || e.innerText || '').trim())(document.activeElement) === {}",
        json!(label)
    ));
}

#[test]
fn a_tela_remove_um_livro_pelo_teclado_e_leva_o_foco_ao_vizinho() {
    let _serial = serial();
    let home = Home::new();
    let second = book(
        SECOND,
        AUTHOR,
        &[("Um", "<p>Outro texto sintético.</p>".to_owned())],
        Vec::new(),
    );
    let files: [(&str, &[u8]); 2] = [("otimizacao.epub", &novel()), ("segundo.epub", &second)];
    let mut app = launch(&home, &files, "");
    study_library(&mut app, "ML");
    import(&mut app);
    let remove = format!("Remover {TITLE} do estudo");

    app.tab_to(&remove);
    app.enter();
    app.wait_text("#confirm-book", "não tem marcações");
    focused(&mut app, "Manter");
    app.screenshot("55-remover-livro-sem-marcacoes");
    app.escape();
    app.wait("document.getElementById('confirm-book') === null");
    focused(&mut app, &remove);
    app.enter();
    focused(&mut app, "Manter");
    app.enter();
    app.wait("document.getElementById('confirm-book') === null");
    focused(&mut app, &remove);
    assert_eq!(count(&home, "SELECT count(*) FROM study_book"), 2);

    app.enter();
    app.tab_to("Remover livro");
    app.enter();
    wait_for("the removal", || {
        (count(&home, "SELECT count(*) FROM study_book") == 1).then_some(())
    });
    app.wait(&format!(
        "!document.getElementById('shelf').innerText.includes({})",
        json!(TITLE)
    ));
    focused(&mut app, SECOND);
    app.tab_to(&format!("Remover {SECOND} do estudo"));
    app.enter();
    app.tab_to("Remover livro");
    app.enter();
    app.wait_text(".page", "Nenhum livro neste estudo");
    app.wait("document.activeElement?.id === 'add-books'");
    app.close();

    assert_eq!(count(&home, "SELECT count(*) FROM study_book"), 0);
    assert_eq!(count(&home, "SELECT count(*) FROM book"), 2);
}

#[test]
fn a_confirmacao_informa_as_marcacoes_e_confere_a_contagem() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    select(&mut app, PHRASE);
    app.key("u", "KeyU", 85, "u");
    wait_annotations(&home, 1);
    app.key("b", "KeyB", 66, "b");
    wait_annotations(&home, 2);
    home.sql()
        .execute(
            "UPDATE annotation SET note = 'Minha nota.' WHERE kind = 'underline'",
            [],
        )
        .expect("note");
    app.escape();
    app.wait("document.getElementById('shelf') !== null");

    app.tab_to(&format!("Remover {TITLE} do estudo"));
    app.enter();
    app.wait_text("#confirm-book", "Serão apagadas 2 marcações e 1 nota.");
    focused(&mut app, "Manter");
    home.sql()
        .execute(
            "INSERT INTO annotation SELECT '00000000-0000-7000-8000-000000000009', space_id, book_sha256, kind, \
             color, cfi, quote, quote_before, quote_after, chapter, NULL, created_at, updated_at, revision \
             FROM annotation WHERE kind = 'bookmark'",
            [],
        )
        .expect("another mark");
    app.tab_to("Remover livro");
    app.enter();
    app.wait_text("#confirm-book", "Serão apagadas 3 marcações e 1 nota.");
    app.wait_text("#confirm-book", "mudaram");
    focused(&mut app, "Manter");
    app.screenshot("56-remover-livro-com-marcacoes");
    assert_eq!(annotations(&home), 3);
    assert_eq!(count(&home, "SELECT count(*) FROM study_book"), 1);

    app.tab_to("Remover livro");
    app.enter();
    app.wait_text(".page", "Nenhum livro neste estudo");
    app.close();
    assert_eq!(annotations(&home), 0);
    assert_eq!(count(&home, "SELECT count(*) FROM study_book"), 0);
}

fn read_only(path: &std::path::Path, on: bool) {
    let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
    permissions.set_readonly(on);
    std::fs::set_permissions(path, permissions).expect("permissions");
}

#[test]
fn a_exportacao_leva_as_marcacoes_e_avisa_o_arquivo_que_falhou() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    select(&mut app, PHRASE);
    app.key("u", "KeyU", 85, "u");
    wait_annotations(&home, 1);
    app.escape();
    app.wait("document.getElementById('shelf') !== null");
    app.escape();
    app.wait("document.getElementById('export') !== null");
    let folder = home.path().join("saida");
    app.page.eval(&format!(
        "document.getElementById('export').open = true; const i = document.getElementById('export-folder'); \
         i.value = {}; i.dispatchEvent(new Event('input', {{ bubbles: true }}))",
        json!(folder.display().to_string())
    ));

    click_button(&mut app, "#export", "Exportar");
    app.wait_text("body", "1 arquivo(s) de marcações de livros");
    let file = folder.join("livros").join(format!("{TITLE} - {AUTHOR}.md"));
    let exported = std::fs::read_to_string(&file).expect("marks file");
    assert!(exported.contains("## Sublinhado"), "{exported}");
    assert!(exported.contains(PHRASE), "{exported}");

    read_only(&file, true);
    click_button(&mut app, "#export", "Exportar");
    click_button(&mut app, "#export", "Substituir arquivos");
    app.wait_text("body", "A exportação não terminou");
    app.wait_text("body", &format!("livros/{TITLE} - {AUTHOR}.md"));
    assert!(!app.text("body").contains("Exportação concluída"));
    app.page
        .eval("document.getElementById('export').scrollIntoView({ block: 'center' })");
    app.screenshot("57-exportacao-com-falha");
    read_only(&file, false);
    app.close();
}
