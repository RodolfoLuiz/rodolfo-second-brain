use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use time::OffsetDateTime;

use crate::books::{PHRASE, TITLE, book, novel};
use crate::harness::{App, Home, serial, wait_for};
use crate::reader::{click_button, wait_annotations};
use crate::reading::{
    count, first_visible, import, in_book, launch, on_screen, open_book, open_library, relaunch, select, study_library,
    wait_book, wait_drawn, wait_on_screen, wait_opened,
};
use crate::scroll::{frame, moved, rest, top_words, wheel};

const OTHER: &str = "Estatística Básica";
const MEAN: &str = "A média resume os valores em um só número.";
const EDITOR: &str = "document.activeElement?.id === 'editor-frame'";
const READER: &str = "document.activeElement?.id === 'reader-frame'";

fn add_class(home: &Home, number: u32, study: &str, title: &str, hours: i64) {
    let start = (OffsetDateTime::now_utc() + time::Duration::hours(hours)).unix_timestamp() * 1000;
    let sql = format!(
        "INSERT INTO class_event VALUES ('0190b8a4-7c2e-7f31-9a4b-0000000000{number}', 'aulas', '{number}', '{title}',
             {start}, {start} + 3600000, 0, 0, (SELECT id FROM space WHERE name = '{study}'), NULL, NULL, NULL, NULL);
         INSERT OR IGNORE INTO class_rule SELECT id, '{study}' FROM space WHERE name = '{study}';"
    );
    home.sql().execute_batch(&sql).expect("class");
}

// "ML" with two books and three classes, and "RL" with one of each; no calendar is connected.
fn studies(home: &Home) -> App {
    let paragraphs = "<p>A mediana divide a amostra em duas metades do mesmo tamanho.</p>".repeat(30);
    let other = book(
        OTHER,
        "Outra Autora",
        &[("Média", format!("<p>{MEAN}</p>{paragraphs}"))],
        vec![],
    );
    let mut app = launch(home, &[("otimizacao.epub", &novel()), ("estatistica.epub", &other)], "");
    app.create_space("RL");
    study_library(&mut app, "ML");
    import(&mut app);
    let foreign = "INSERT INTO book VALUES (printf('%064d', 7), 10, 'Livro só de RL', '', NULL, NULL, NULL);
         INSERT INTO study_book SELECT id, printf('%064d', 7), 'rl', NULL, 1 FROM space WHERE name = 'RL';";
    home.sql().execute_batch(foreign).expect("book of the other study");
    add_class(home, 11, "ML", "ML T1", 2);
    add_class(home, 12, "ML", "ML T2", 90);
    add_class(home, 13, "ML", "ML T3", -900);
    add_class(home, 21, "RL", "RL P1", 1);
    app
}

fn open_classes(app: &mut App, study: &str) {
    app.control('1');
    app.wait("document.getElementById('spaces') !== null");
    app.open_space(study);
    app.wait("document.getElementById('classes') !== null");
    app.page.eval("document.getElementById('classes').click()");
    app.wait("document.getElementById('class-list') !== null");
}

fn choices(app: &mut App) -> Vec<String> {
    app.wait("document.activeElement?.id === 'pick-filter'");
    let found = app
        .page
        .eval("[...document.querySelectorAll('#choices button')].map(b => b.innerText.trim())");
    let found = found.as_array().expect("choices").iter();
    found.map(|one| one.as_str().expect("label").to_owned()).collect()
}

fn choose(app: &mut App, label: &str) {
    app.wait("document.activeElement?.id === 'pick-filter'");
    click_button(app, "#choices", label);
    app.wait("document.getElementById('picker') === null");
}

// From the classes of the study.
fn open_pair(app: &mut App, class: &str, book: &str) {
    click_button(app, "#class-list", &format!("Abrir {class} com livro"));
    choose(app, book);
    app.wait_text("#class-title", class);
    wait_opened(app);
}

fn beside(home: &Home) -> App {
    let mut app = studies(home);
    open_classes(&mut app, "ML");
    open_pair(&mut app, "ML T1", TITLE);
    app.wait_editor();
    app
}

fn change(app: &mut App, control: &str, label: &str) {
    click_button(app, ".class-head", control);
    choose(app, label);
}

fn change_class(app: &mut App, class: &str) {
    change(app, "Trocar aula", class);
    app.wait_text("#class-title", class);
}

fn change_book(app: &mut App, book: &str) {
    change(app, "Trocar livro", book);
    app.wait_text(".reader-title h1", book);
    wait_opened(app);
}

fn show_marks(app: &mut App) {
    app.wait("document.getElementById('tab-marks') !== null");
    app.page.eval("document.getElementById('tab-marks').click()");
    app.wait("document.getElementById('class-marks') !== null");
}

fn body(home: &Home, title: &str) -> String {
    home.text(&format!("SELECT body FROM note WHERE title LIKE '{title} (%'"))
        .unwrap_or_default()
}

fn wait_body(home: &Home, title: &str, text: &str) {
    wait_for(text, || (body(home, title) == text).then_some(()));
}

fn class_of(home: &Home, quote: &str) -> Option<String> {
    home.text(&format!(
        "SELECT title FROM annotation a JOIN annotation_class c ON c.annotation_id = a.id
             JOIN class_event e ON e.id = c.class_id WHERE a.quote = '{quote}'"
    ))
}

fn wait_class(home: &Home, quote: &str, class: Option<&str>) {
    wait_for(&format!("the class {class:?}"), || {
        (class_of(home, quote).as_deref() == class).then_some(())
    });
}

fn highlight(app: &mut App, home: &Home, text: &str, total: i64) {
    select(app, text);
    app.key("1", "Digit1", 49, "1");
    wait_annotations(home, total);
}

fn edit_mark(app: &mut App) {
    app.page.eval("document.querySelector('.reader aside') ?? 0");
    if app.page.eval("document.getElementById('marks') === null") == json!(true) {
        click_button(app, ".reader-bar", "Marcações");
    }
    app.wait("document.getElementById('marks') !== null");
}

fn fail_notes(home: &Home) {
    home.sql()
        .execute_batch("CREATE TRIGGER fail BEFORE UPDATE ON note BEGIN SELECT RAISE(ABORT, 'disco cheio'); END")
        .expect("trigger");
}

#[test]
fn escrever_com_o_livro_aberto() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    app.screenshot("90-lado-a-lado");
    let start = rest(&app);

    app.type_text("Primeira parte.");
    wheel(&mut app, 200.0);
    assert!((rest(&app).1 - start.1 - 200.0).abs() < 2.0);
    let place = moved(&app);
    app.wait(EDITOR);
    app.type_text(" Segunda b, m e t.");

    wait_body(&home, "ML T1", "Primeira parte. Segunda b, m e t.");
    assert_eq!(moved(&app), place);
    assert_eq!(app.page.eval("document.querySelector('aside') === null"), json!(true));
    app.wait_saved();
    app.close();
}

#[test]
fn abrir_um_livro_pela_aula() {
    let _serial = serial();
    let home = Home::new();
    let mut app = studies(&home);
    open_book(&mut app, TITLE);
    wheel(&mut app, 700.0);
    rest(&app);
    let place = top_words(&app);
    app.escape();
    app.wait("document.getElementById('shelf') !== null");

    open_classes(&mut app, "ML");
    open_pair(&mut app, "ML T1", TITLE);

    app.wait_editor();
    rest(&app);
    assert_eq!(top_words(&app), place);
    assert_eq!(
        app.page
            .eval("document.getElementById('note-title').value.startsWith('ML T1 (')"),
        json!(true)
    );
    app.type_text("pronta");
    wait_body(&home, "ML T1", "pronta");
    app.close();
}

#[test]
fn voltar_a_uma_aula() {
    let _serial = serial();
    let home = Home::new();
    let mut app = studies(&home);
    open_classes(&mut app, "ML");
    let label = "Abrir ML T1 com livro";
    click_button(&mut app, "#class-list", label);
    let first = choices(&mut app);
    assert_eq!(first.len(), 2, "{first:?}");
    let chosen = first[1].clone();
    choose(&mut app, &chosen);
    app.wait_text("#class-title", "ML T1");
    wait_opened(&mut app);
    app.escape();
    app.wait("document.getElementById('class-list') !== null");

    click_button(&mut app, "#class-list", label);

    let again = choices(&mut app);
    assert_eq!(again, [first[1].clone(), first[0].clone()]);
    app.wait_text("#choices li", "último usado nesta aula");
    app.screenshot("91-escolher-o-livro");
    assert_eq!(
        app.page.eval("document.getElementById('reader-frame') === null"),
        json!(true)
    );
    app.escape();
    app.wait("document.getElementById('picker') === null && document.activeElement?.id.startsWith('with-book-')");
    app.close();
}

#[test]
fn aula_sem_livro() {
    let _serial = serial();
    let home = Home::new();
    let mut app = studies(&home);
    open_classes(&mut app, "ML");
    click_button(&mut app, "#class-list", "Anotar ML T2");
    app.wait_editor();
    app.type_text("sem livro");
    wait_body(&home, "ML T2", "sem livro");
    let alone = "document.getElementById('reader-frame') === null && document.getElementById('picker') === null";
    assert_eq!(app.page.eval(alone), json!(true));
    app.close();
}

#[test]
fn estudo_sem_livros_indica_onde_adicionar() {
    let _serial = serial();
    let home = Home::new();
    let mut app = App::ready(&home);
    app.create_space("ML");
    add_class(&home, 11, "ML", "ML T1", 2);
    open_classes(&mut app, "ML");
    click_button(&mut app, "#class-list", "Abrir ML T1 com livro");
    app.wait_text("#picker", "Este estudo ainda não tem livros.");
    click_button(&mut app, "#picker", "Adicionar livros");
    app.wait("document.getElementById('add-books') !== null");
    app.close();
}

#[test]
fn abrir_uma_aula_pelo_livro() {
    let _serial = serial();
    let home = Home::new();
    let mut app = studies(&home);
    open_book(&mut app, TITLE);
    wheel(&mut app, 700.0);
    rest(&app);
    let place = top_words(&app);
    app.page
        .eval("document.getElementById('reader-frame').dataset.same = 'yes'");

    click_button(&mut app, ".reader-bar", "Estudar com uma aula");
    assert_eq!(
        choices(&mut app),
        ["ML T1", "ML T2", "ML T3"],
        "a mais próxima vem primeiro"
    );
    app.type_text("t2");
    app.wait("document.querySelectorAll('#choices button').length === 1");
    app.enter();

    app.wait_text("#class-title", "ML T2");
    app.wait_editor();
    rest(&app);
    assert_eq!(top_words(&app), place);
    let same = app.page.eval("document.getElementById('reader-frame').dataset.same");
    assert_eq!(same, json!("yes"), "o livro foi recarregado");
    click_button(&mut app, ".class-head", "Fechar aula");
    app.wait("document.querySelector('.class-head') === null");
    rest(&app);
    assert_eq!(top_words(&app), place);
    let same = app.page.eval("document.getElementById('reader-frame').dataset.same");
    assert_eq!(same, json!("yes"));
    app.close();
}

#[test]
fn escolha_limitada_ao_estudo() {
    let _serial = serial();
    let home = Home::new();
    let mut app = studies(&home);
    open_classes(&mut app, "ML");
    click_button(&mut app, "#class-list", "Abrir ML T1 com livro");
    let mut books = choices(&mut app);
    books.sort();
    assert_eq!(books, [OTHER, TITLE]);
    choose(&mut app, TITLE);
    wait_opened(&mut app);
    click_button(&mut app, ".class-head", "Trocar aula");
    assert_eq!(choices(&mut app), ["ML T2", "ML T3"]);
    app.close();
}

#[test]
fn trocar_de_livro_na_mesma_aula() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    app.type_text("continua aberta");
    highlight(&mut app, &home, PHRASE, 1);

    change_book(&mut app, OTHER);

    wait_on_screen(&app, MEAN);
    assert_eq!(app.editor_text(), "continua aberta");
    assert_eq!(app.text("#class-title"), "ML T1");
    show_marks(&mut app);
    app.wait_text("#class-marks", PHRASE);
    app.wait_text("#class-marks", TITLE);
    click_button(&mut app, ".class-head", "Fechar livro");
    app.wait("document.querySelector('.reader') === null && document.getElementById('note-title').value.startsWith('ML T1 (')");
    assert_eq!(body(&home, "ML T1"), "continua aberta");
    assert_eq!(class_of(&home, PHRASE).as_deref(), Some("ML T1"));
    app.close();
}

#[test]
fn agenda_indisponivel() {
    let _serial = serial();
    let home = Home::new();
    let mut app = studies(&home);
    open_classes(&mut app, "ML");
    app.wait_text("#class-connection", "A agenda não está conectada.");
    open_pair(&mut app, "ML T1", TITLE);
    highlight(&mut app, &home, PHRASE, 1);
    wait_class(&home, PHRASE, Some("ML T1"));
    app.close();
}

#[test]
fn troca_com_texto_que_nao_salva() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    fail_notes(&home);
    app.type_text("não pode sumir");
    app.wait_text("#save-error", "A nota não foi salva");
    for (control, label) in [("Trocar aula", "ML T2"), ("Trocar livro", OTHER)] {
        change(&mut app, control, label);
        app.wait_text("[role=alert]", "Sair sem salvar");
        app.screenshot("92-troca-sem-salvar");
        assert_eq!(app.text("#class-title"), "ML T1");
        assert_eq!(app.text(".reader-title h1"), TITLE);
        assert_eq!(app.editor_text(), "não pode sumir");
        click_button(&mut app, ".alerts", "Continuar editando");
        app.wait("document.querySelector('.alerts [role=alert]') === null");
    }
    home.sql().execute_batch("DROP TRIGGER fail").expect("drop");
    change_class(&mut app, "ML T2");
    assert_eq!(body(&home, "ML T1"), "não pode sumir");
    app.wait_editor();
    assert_eq!(app.editor_text(), "");
    app.close();
}

#[test]
fn nota_do_trecho_que_nao_salva_segura_a_troca() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    highlight(&mut app, &home, PHRASE, 1);
    home.sql()
        .execute_batch(
            "CREATE TRIGGER fail BEFORE UPDATE OF note ON annotation BEGIN SELECT RAISE(ABORT, 'disco'); END",
        )
        .expect("trigger");
    edit_mark(&mut app);
    click_button(&mut app, "#marks", "Anotar");
    app.wait("document.activeElement?.id === 'mark-note'");
    app.type_text("fica aqui");
    app.wait_text("#note-error", "A nota não foi salva.");
    change(&mut app, "Trocar livro", OTHER);
    app.wait_text("[role=alert]", "Sair sem salvar");
    assert_eq!(app.text(".reader-title h1"), TITLE);
    assert_eq!(
        app.page.eval("document.getElementById('mark-note').value"),
        json!("fica aqui")
    );

    home.sql().execute_batch("DROP TRIGGER fail").expect("drop");
    click_button(&mut app, ".alerts", "Tentar de novo");
    app.wait_text(".reader-title h1", OTHER);
    assert_eq!(home.text("SELECT note FROM annotation").as_deref(), Some("fica aqui"));
    app.close();
}

#[test]
fn sair_sem_salvar_troca_de_aula_e_o_livro_continua_utilizavel() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    fail_notes(&home);
    app.type_text("descartada");
    app.wait_text("#save-error", "A nota não foi salva");
    change(&mut app, "Trocar aula", "ML T2");
    app.wait_text("[role=alert]", "Sair sem salvar");
    click_button(&mut app, ".alerts", "Sair sem salvar");
    app.wait_text("#class-title", "ML T2");
    wait_opened(&mut app);
    let before = rest(&app);
    wheel(&mut app, 150.0);
    assert!((rest(&app).1 - before.1 - 150.0).abs() < 2.0);
    app.close();
}

#[test]
fn nota_da_aula_na_lixeira_mostra_o_aviso_e_mantem_as_marcacoes() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    highlight(&mut app, &home, PHRASE, 1);
    app.page.eval("document.querySelector('.note-head .more').open = true");
    click_button(&mut app, ".note-head", "Mover para a lixeira");
    app.wait_text("#class-note-missing", "está na lixeira");
    app.wait_text("#class-marks", PHRASE);
    assert_eq!(app.text("#class-title"), "ML T1");
    app.screenshot("93-nota-na-lixeira");
    select(&mut app, "a taxa de aprendizado controla");
    app.key("2", "Digit2", 50, "2");
    wait_annotations(&home, 2);
    app.wait_text("#class-marks", "a taxa de aprendizado controla");
    change_book(&mut app, OTHER);
    app.wait_text("#class-note-missing", "está na lixeira");
    app.close();
}

fn sides(app: &mut App) -> (f64, f64) {
    let found = app.page.eval(
        "[document.querySelector('.reader'), document.querySelector('.class-head')].map(e => e.getBoundingClientRect().width)",
    );
    (found[0].as_f64().expect("book"), found[1].as_f64().expect("class"))
}

#[test]
fn menor_largura_da_janela() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    app.page.call(
        "Emulation.setDeviceMetricsOverride",
        json!({ "width": 720, "height": 480, "deviceScaleFactor": 1, "mobile": false }),
    );
    app.wait("innerWidth === 720");
    rest(&app);
    let (left, right) = sides(&mut app);
    assert!(left >= 320.0 && right >= 320.0, "{left} e {right}");
    app.screenshot("94-menor-janela");
    let overflow = app.page.eval(
        "[document.documentElement, document.querySelector('main'), document.querySelector('.class-head'), \
          document.querySelector('.note-head'), document.querySelector('.reader-bar')].map(e => e.scrollWidth - e.clientWidth)",
    );
    assert_eq!(overflow, json!([0, 0, 0, 0, 0]));
    let editor = app
        .page
        .eval("(r => [r.right <= innerWidth, r.bottom <= innerHeight, r.height > 100])(document.getElementById('editor-frame').getBoundingClientRect())");
    assert_eq!(editor, json!([true, true, true]));
    assert!(frame(&mut app).height > 200.0);
    app.type_text("cabe");
    wait_body(&home, "ML T1", "cabe");
    let before = rest(&app);
    wheel(&mut app, 60.0);
    assert!(rest(&app).1 > before.1);
    app.close();
}

const UNREADABLE: &str = "(() => {
    const rgb = (text) => text.match(/[\\d.]+/g).map(Number);
    const light = (c) => c.slice(0, 3).map(v => v / 255).map(v => v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)
        .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
    const behind = (e) => { for (; e; e = e.parentElement) { const c = rgb(getComputedStyle(e).backgroundColor); if (c[3] !== 0) return c; } return [255, 255, 255]; };
    const bad = [];
    for (const e of document.querySelectorAll('.class-head *, .class-marks *, .note-head *, .reader-bar *, #picker *, #divider')) {
        if (!e.checkVisibility()) continue;
        const named = e.getAttribute('aria-label') || e.labels?.[0]?.innerText || (e.tagName !== 'INPUT' && e.innerText.trim());
        if (e.matches('button, input, select, [role=separator]') && !named) bad.push(['sem nome', e.outerHTML.slice(0, 120)]);
        if (![...e.childNodes].some(n => n.nodeType === 3 && n.data.trim()) || e.disabled) continue;
        const [a, b] = [light(rgb(getComputedStyle(e).color)), light(behind(e))];
        const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
        if (ratio < 4.5) bad.push([ratio.toFixed(2), e.outerHTML.slice(0, 120)]);
    }
    return bad;
})()";

#[test]
fn controles_novos_tem_nome_e_contraste() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    app.screenshot("98-divisoria");
    assert_eq!(app.page.eval(UNREADABLE), json!([]));
    highlight(&mut app, &home, PHRASE, 1);
    show_marks(&mut app);
    app.wait_text("#class-marks", PHRASE);
    assert_eq!(app.page.eval(UNREADABLE), json!([]));
    for control in ["Trocar livro", "Trocar aula"] {
        click_button(&mut app, ".class-head", control);
        choices(&mut app);
        assert_eq!(app.page.eval(UNREADABLE), json!([]));
        app.escape();
        app.wait("document.getElementById('picker') === null");
    }
    app.close();
}

#[test]
fn menu_recolhido() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    assert_eq!(app.page.eval("document.querySelector('nav') === null"), json!(true));
    let before = sides(&mut app);
    click_button(&mut app, ".reader-bar", "Menu");
    app.wait("document.querySelector('nav')?.checkVisibility() === true");
    assert_eq!(sides(&mut app), before, "o menu não pode empurrar o livro");
    app.screenshot("95-menu-sobre-o-livro");
    app.escape();
    app.wait("document.querySelector('nav') === null && document.activeElement?.id === 'show-menu'");
    click_button(&mut app, ".reader-bar", "Menu");
    click_button(&mut app, "nav", "Projetos");
    app.wait("document.querySelector('.reader') === null && document.querySelector('nav') !== null");

    open_classes(&mut app, "ML");
    open_pair(&mut app, "ML T1", TITLE);
    app.wait("document.querySelector('nav') === null");
    app.control('2');
    app.wait("document.querySelector('.reader') === null && document.querySelector('nav') !== null");
    open_classes(&mut app, "ML");
    open_pair(&mut app, "ML T1", TITLE);
    click_button(&mut app, ".class-head", "Fechar aula");
    app.wait("document.querySelector('nav') !== null && document.querySelector('.reader') !== null");
    app.close();
}

#[test]
fn ajustar_a_divisoria() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    wheel(&mut app, 700.0);
    rest(&app);
    let place = top_words(&app);
    let start = sides(&mut app);
    app.page.eval("document.getElementById('divider').focus()");
    app.key("ArrowRight", "ArrowRight", 39, "");
    app.key("ArrowRight", "ArrowRight", 39, "");
    let wider = wait_for("a wider book", || {
        let now = sides(&mut app);
        (now.0 > start.0 + 100.0).then_some(now)
    });
    rest(&app);
    assert_eq!(top_words(&app), place);

    let grip = app
        .page
        .eval("(r => [r.x + r.width / 2, r.y + 200])(document.getElementById('divider').getBoundingClientRect())");
    let (x, y) = (grip[0].as_f64().expect("x"), grip[1].as_f64().expect("y"));
    app.mouse("mouseMoved", x, y, 0);
    app.mouse("mousePressed", x, y, 1);
    app.wait("document.querySelector('.drag-layer') !== null");
    // No hand is faster than the frame that puts the layer over the book.
    rest(&app);
    app.mouse("mouseMoved", x - 40.0, y, 1);
    app.mouse("mouseMoved", x - 90.0, y, 1);
    app.mouse("mouseReleased", x - 90.0, y, 0);
    app.mouse("mouseMoved", x - 90.0, y + 1.0, 0);
    app.wait("document.querySelector('.drag-layer') === null");
    let dragged = sides(&mut app);
    assert!(
        (wider.0 - dragged.0 - 90.0).abs() < 6.0,
        "de {wider:?} para {dragged:?}"
    );
    rest(&app);
    assert_eq!(top_words(&app), place);

    app.escape();
    app.wait("document.getElementById('class-list') !== null");
    open_pair(&mut app, "ML T2", TITLE);
    let again = sides(&mut app);
    assert!((again.0 - dragged.0).abs() < 2.0, "{again:?}");
    rest(&app);
    assert_eq!(top_words(&app), place);
    app.close();
    let mut app = relaunch(&home);
    open_classes(&mut app, "ML");
    open_pair(&mut app, "ML T1", OTHER);
    let again = sides(&mut app);
    assert!((again.0 - dragged.0).abs() < 2.0, "{again:?}");
    app.close();
}

#[test]
fn alternar_pelo_teclado() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    let f6 = |app: &mut App| app.key("F6", "F6", 117, "");
    f6(&mut app);
    app.wait(READER);
    let before = rest(&app);
    app.key("PageDown", "PageDown", 34, "");
    wait_for("the next screen", || (moved(&app).1 > before.1).then_some(()));
    f6(&mut app);
    app.wait_editor();
    app.type_text("de volta");
    wait_body(&home, "ML T1", "de volta");
    show_marks(&mut app);
    f6(&mut app);
    app.wait(READER);
    f6(&mut app);
    app.wait("document.activeElement?.id === 'class-marks'");
    app.close();
}

#[test]
fn o_modo_foco_mantem_a_aula_identificada() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    app.key("F11", "F11", 122, "");
    app.wait("document.querySelector('.reader-bar') === null");
    assert_eq!(app.text("#class-title"), "ML T1");
    app.screenshot("96-foco-com-aula");
    app.escape();
    app.wait("document.querySelector('.reader-bar') !== null && document.querySelector('.class-head') !== null");
    app.close();
}

#[test]
fn marcar_com_a_aula_aberta() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    highlight(&mut app, &home, PHRASE, 1);
    wait_drawn(&app, &["yellow"]);
    assert_eq!(class_of(&home, PHRASE).as_deref(), Some("ML T1"));
    app.wait_text("#tab-marks", "Marcações (1)");
    show_marks(&mut app);
    app.wait_text("#class-marks", PHRASE);
    click_button(&mut app, ".reader-bar", "Marcar página");
    wait_annotations(&home, 2);
    app.wait_text("#tab-marks", "Marcações (2)");
    app.screenshot("97-marcacoes-da-aula");
    app.close();
}

#[test]
fn marcar_sem_aula_aberta() {
    let _serial = serial();
    let home = Home::new();
    let mut app = studies(&home);
    open_book(&mut app, TITLE);
    highlight(&mut app, &home, PHRASE, 1);
    wait_drawn(&app, &["yellow"]);
    assert_eq!(count(&home, "SELECT count(*) FROM annotation_class"), 0);
    app.close();
}

// A mark made in the book alone, then the class opened beside it.
fn old_mark(home: &Home) -> App {
    let mut app = studies(home);
    open_book(&mut app, TITLE);
    highlight(&mut app, home, PHRASE, 1);
    click_button(&mut app, ".reader-bar", "Estudar com uma aula");
    choose(&mut app, "ML T1");
    app.wait_editor();
    app
}

#[test]
fn anotar_um_trecho_antigo_na_aula() {
    let _serial = serial();
    let home = Home::new();
    let mut app = old_mark(&home);
    edit_mark(&mut app);
    click_button(&mut app, "#marks", "Anotar");
    app.wait("document.activeElement?.id === 'mark-note'");
    assert_eq!(class_of(&home, PHRASE), None, "só abrir a nota não vincula");
    app.type_text("anotado agora");
    wait_class(&home, PHRASE, Some("ML T1"));
    app.type_text(" e depois");
    wait_for("the whole note", || {
        (home.text("SELECT note FROM annotation").as_deref() == Some("anotado agora e depois")).then_some(())
    });
    app.wait_text("#note-status", "Salvo");
    show_marks(&mut app);
    app.wait_text("#class-marks", "anotado agora e depois");
    app.close();
}

#[test]
fn trocar_so_a_cor_nao_vincula_e_marcar_de_novo_vincula() {
    let _serial = serial();
    let home = Home::new();
    let mut app = old_mark(&home);
    edit_mark(&mut app);
    app.page.eval(
        "(s => { s.value = 'green'; s.dispatchEvent(new Event('change', { bubbles: true })); })(document.querySelector('#marks select'))",
    );
    wait_drawn(&app, &["green"]);
    assert_eq!(class_of(&home, PHRASE), None);
    click_button(&mut app, ".reader-bar", "Marcações");
    app.wait("document.getElementById('marks') === null");
    select(&mut app, PHRASE);
    app.key("3", "Digit3", 51, "3");
    wait_drawn(&app, &["blue"]);
    wait_class(&home, PHRASE, Some("ML T1"));
    assert_eq!(count(&home, "SELECT count(*) FROM annotation"), 1);
    app.close();
}

#[test]
fn trecho_de_outra_aula() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    highlight(&mut app, &home, PHRASE, 1);
    change_class(&mut app, "ML T2");
    select(&mut app, PHRASE);
    app.key("2", "Digit2", 50, "2");
    wait_drawn(&app, &["green"]);
    assert_eq!(class_of(&home, PHRASE).as_deref(), Some("ML T1"));
    app.wait_text("#tab-marks", "Marcações (0)");
    app.close();
}

#[test]
fn marcacoes_de_dois_livros() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    highlight(&mut app, &home, PHRASE, 1);
    change_book(&mut app, OTHER);
    highlight(&mut app, &home, MEAN, 2);
    show_marks(&mut app);
    for text in [PHRASE, TITLE, "Descida do gradiente", MEAN, OTHER] {
        app.wait_text("#class-marks", text);
    }
    edit_mark(&mut app);
    click_button(&mut app, "#marks", "Remover");
    wait_annotations(&home, 1);
    app.wait_text("#tab-marks", "Marcações (1)");
    assert!(!app.text("#class-marks").contains(MEAN));
    app.close();
}

#[test]
fn ir_ao_trecho_pela_aula() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    app.type_text("minha nota");
    highlight(&mut app, &home, PHRASE, 1);
    wheel(&mut app, 900.0);
    rest(&app);
    assert!(!on_screen(&app, PHRASE));
    show_marks(&mut app);
    click_button(&mut app, "#class-marks", "Ir ao trecho");
    wait_on_screen(&app, PHRASE);

    wheel(&mut app, 900.0);
    rest(&app);
    change_book(&mut app, OTHER);
    click_button(&mut app, "#class-marks", "Ir ao trecho");
    app.wait_text(".reader-title h1", TITLE);
    wait_opened(&mut app);
    wait_on_screen(&app, PHRASE);
    assert_eq!(app.text("#class-title"), "ML T1");
    assert_eq!(app.editor_text(), "minha nota");
    app.close();
}

#[test]
fn trecho_nao_localizado_continua_na_aula() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    highlight(&mut app, &home, PHRASE, 1);
    app.close();
    home.sql()
        .execute_batch(
            "UPDATE annotation SET quote = 'Uma frase que o livro não tem.', cfi = 'epubcfi(/6/6!/4/4,/1:0,/1:12)'",
        )
        .expect("lost");
    let mut app = relaunch(&home);
    open_classes(&mut app, "ML");
    app.wait_text("#class-list", "1 marcação");
    open_pair(&mut app, "ML T1", TITLE);
    show_marks(&mut app);
    app.wait_text("#class-marks", "Uma frase que o livro não tem.");
    app.wait_text("#class-marks", "o trecho não foi encontrado");
    assert!(!app.text("#class-marks").contains("Ir ao trecho"));
    app.close();
}

#[test]
fn vincular_uma_marcacao_antiga() {
    let _serial = serial();
    let home = Home::new();
    let mut app = old_mark(&home);
    let stored = "SELECT revision || color || cfi || updated_at FROM annotation";
    let before = home.text(stored);
    edit_mark(&mut app);
    click_button(&mut app, "#marks", "Vincular a uma aula");
    assert_eq!(choices(&mut app), ["ML T1", "ML T2", "ML T3"]);
    choose(&mut app, "ML T1");
    wait_class(&home, PHRASE, Some("ML T1"));
    app.wait_text("#marks", "Aula: ML T1");
    app.wait_text("#tab-marks", "Marcações (1)");
    assert_eq!(home.text(stored), before);
    app.wait("document.activeElement?.id.startsWith('book-class-')");
    click_button(&mut app, "#marks", "Aula: ML T1");
    choose(&mut app, "ML T2");
    wait_class(&home, PHRASE, Some("ML T2"));
    app.wait_text("#tab-marks", "Marcações (0)");
    app.close();
}

#[test]
fn desvincular() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    highlight(&mut app, &home, PHRASE, 1);
    home.sql()
        .execute_batch("UPDATE annotation SET note = 'fica no livro'")
        .expect("note");
    show_marks(&mut app);
    click_button(&mut app, "#class-marks", "Aula: ML T1");
    choose(&mut app, "Sem aula");
    wait_class(&home, PHRASE, None);
    app.wait_text("#class-marks", "Nenhuma marcação nesta aula.");
    wait_drawn(&app, &["yellow"]);
    assert_eq!(
        home.text("SELECT note FROM annotation").as_deref(),
        Some("fica no livro")
    );
    app.close();
}

#[test]
fn mudar_o_vinculo_com_a_nota_em_edicao_nao_gera_conflito() {
    let _serial = serial();
    let home = Home::new();
    let mut app = old_mark(&home);
    edit_mark(&mut app);
    click_button(&mut app, "#marks", "Anotar");
    app.wait("document.activeElement?.id === 'mark-note'");
    app.type_text("primeira");
    wait_class(&home, PHRASE, Some("ML T1"));
    click_button(&mut app, "#marks", "Aula: ML T1");
    choose(&mut app, "ML T3");
    wait_class(&home, PHRASE, Some("ML T3"));
    app.page
        .eval("(t => { t.focus(); t.setSelectionRange(t.value.length, t.value.length); })(document.getElementById('mark-note'))");
    app.type_text(" segunda");
    wait_for("the note", || {
        (home.text("SELECT note FROM annotation").as_deref() == Some("primeira segunda")).then_some(())
    });
    assert_eq!(class_of(&home, PHRASE).as_deref(), Some("ML T3"));
    assert!(!app.text("#marks").contains("Conflito"));
    app.close();
}

#[test]
fn estudo_arquivado() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    highlight(&mut app, &home, PHRASE, 1);
    app.close();
    let archive = "UPDATE space SET archived = 1 WHERE name = 'ML'";
    home.sql().execute(archive, []).expect("archive");
    let mut app = relaunch(&home);
    app.control('1');
    app.wait_text(".page", "Arquivados (1)");
    app.page.eval("document.querySelector('.page details').open = true");
    click_button(&mut app, ".page details", "Livros");
    app.wait_text(".page", "Estudo arquivado");
    open_book(&mut app, TITLE);
    click_button(&mut app, ".reader-bar", "Estudar com uma aula");
    assert_eq!(choices(&mut app), ["ML T1"]);
    choose(&mut app, "ML T1");
    app.wait_text("#class-title", "ML T1");
    wait_drawn(&app, &["yellow"]);
    show_marks(&mut app);
    app.wait_text("#class-marks", PHRASE);
    edit_mark(&mut app);
    let locked: Value = app
        .page
        .eval("[...document.querySelectorAll('[id*=-class-]')].map(b => b.disabled)");
    assert_eq!(locked, json!([true, true]));
    app.close();
    assert_eq!(class_of(&home, PHRASE).as_deref(), Some("ML T1"));
}

#[test]
fn abrir_a_mesma_aula_de_novo_nao_perde_o_editor() {
    let _serial = serial();
    let home = Home::new();
    let mut app = beside(&home);
    app.type_text("um");
    change_class(&mut app, "ML T2");
    app.wait_editor();
    app.type_text("dois");
    change_class(&mut app, "ML T1");
    app.wait_editor();
    app.wait_frame("document.querySelector('.cm-content').innerText.includes('um')");
    assert_eq!(body(&home, "ML T2"), "dois");
    assert!(!first_visible(&app).is_empty());
    wait_book(&app, "d.title.length > 0");
    assert!(in_book(&app, "true").is_some());
    thread::sleep(Duration::from_millis(100));
    open_library(&mut app, "ML");
    app.close();
}
