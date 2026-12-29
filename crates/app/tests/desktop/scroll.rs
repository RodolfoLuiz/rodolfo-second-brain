use std::thread;
use std::time::Duration;

use serde_json::json;

use crate::books::{AUTHOR, PHRASE, TITLE, book, novel};
use crate::harness::{App, Home, serial, wait_for};
use crate::reader::{click_button, ml_with_novel, wait_annotations, wait_underlined};
use crate::reading::{
    first_visible, import, in_book, launch, on_screen, open_book, open_library, relaunch, select, study_library,
    wait_book, wait_on_screen,
};

const FIRST: &str = "Descida do gradiente";
const SECOND: &str = "Tabelas, código e fórmulas";
const LAST: &str = "Convergência";
// Longer than any pause inside a gesture.
const REST: Duration = Duration::from_millis(500);

pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

pub fn frame(app: &mut App) -> Frame {
    let found = app
        .page
        .eval("(r => [r.x, r.y, r.width, r.height])(document.getElementById('reader-frame').getBoundingClientRect())");
    let side = |index: usize| found[index].as_f64().expect("side");
    Frame {
        x: side(0),
        y: side(1),
        width: side(2),
        height: side(3),
    }
}

pub fn wheel_at(app: &mut App, x: f64, y: f64, delta: f64) {
    let params = json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": 0, "deltaY": delta });
    app.page.call("Input.dispatchMouseEvent", params);
}

pub fn wheel(app: &mut App, delta: f64) {
    let frame = frame(app);
    wheel_at(app, frame.x + frame.width / 2.0, frame.y + frame.height / 2.0, delta);
}

// How far the chapter moved, sideways and down.
pub fn moved(app: &App) -> (f64, f64) {
    let place = in_book(app, "(r => [-r.x, -r.y])(f.getBoundingClientRect())").expect("chapter");
    (place[0].as_f64().expect("x"), place[1].as_f64().expect("y"))
}

pub fn rest(app: &App) -> (f64, f64) {
    let mut last = moved(app);
    wait_for("the book to stand still", || {
        thread::sleep(REST);
        let now = moved(app);
        let still = now == last;
        last = now;
        still.then_some(now)
    })
}

fn in_chapter(app: &App, title: &str) -> bool {
    in_book(app, "d.title") == Some(json!(title))
}

fn wait_chapter(app: &App, title: &str) {
    wait_for(title, || in_chapter(app, title).then_some(()));
}

fn to_the_end(app: &mut App) {
    let before = rest(app);
    for _ in 0..200 {
        wheel(app, 600.0);
        let end = in_book(
            app,
            "f.getBoundingClientRect().bottom <= f.parentElement.parentElement.getBoundingClientRect().bottom + 2",
        );
        if end == Some(json!(true)) {
            assert!(rest(app).1 > before.1, "the chapter did not scroll");
            return;
        }
    }
    panic!("no end of the chapter");
}

#[test]
fn gesto_curto() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    let start = rest(&app);
    wheel(&mut app, 12.0);
    let down = rest(&app);
    assert!(
        (down.1 - start.1 - 12.0).abs() < 1.5 && (down.0 - start.0).abs() < 1.5,
        "12 px down moved the book from {start:?} to {down:?}"
    );
    wheel(&mut app, -5.0);
    let up = rest(&app);
    assert!(
        (down.1 - up.1 - 5.0).abs() < 1.5,
        "5 px up moved the book from {down:?} to {up:?}"
    );
    app.close();
}

#[test]
fn gestos_seguidos() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    let start = rest(&app);
    for _ in 0..10 {
        wheel(&mut app, 100.0);
    }
    let end = rest(&app);
    assert!(
        (end.1 - start.1 - 1000.0).abs() < 2.0 && (end.0 - start.0).abs() < 1.5,
        "ten notches of 100 px moved the book from {start:?} to {end:?}"
    );
    app.close();
}

#[test]
fn ponteiro_na_margem_do_livro() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    let frame = frame(&mut app);
    for x in [frame.x + 12.0, frame.x + 48.0, frame.x + frame.width - 12.0] {
        let before = rest(&app);
        wheel_at(&mut app, x, frame.y + frame.height / 2.0, 80.0);
        let after = rest(&app);
        assert!(
            (after.1 - before.1 - 80.0).abs() < 1.5,
            "80 px at x = {x} moved the book from {before:?} to {after:?}"
        );
    }
    app.close();
}

#[test]
fn retomar_no_modo_de_rolagem() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    for _ in 0..7 {
        wheel(&mut app, 130.0);
    }
    let place = rest(&app);
    assert!(place.1 > 800.0, "the book is at {place:?}");
    let here = first_visible(&app);
    app.escape();
    app.wait("document.getElementById('shelf') !== null");
    open_book(&mut app, TITLE);
    wait_for("the same place", || (first_visible(&app) == here).then_some(()));
    let back = rest(&app);
    assert!(
        (back.1 - place.1).abs() < 24.0,
        "left at {place:?} and back at {back:?}"
    );
    app.close();
}

#[test]
fn fim_do_capitulo() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    to_the_end(&mut app);
    assert!(in_chapter(&app, FIRST));
    wheel(&mut app, 30.0);
    wait_chapter(&app, SECOND);
    wait_on_screen(&app, "A tabela resume os métodos.");
    app.wait_text("#chapter", SECOND);
    app.close();
}

#[test]
fn comeco_do_capitulo() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    to_the_end(&mut app);
    let end = rest(&app);
    wheel(&mut app, 30.0);
    wait_chapter(&app, SECOND);
    rest(&app);
    wheel(&mut app, -30.0);
    wait_chapter(&app, FIRST);
    let back = rest(&app);
    assert!(
        (back.1 - end.1).abs() < 3.0,
        "the chapter ends at {end:?} and opened at {back:?}"
    );
    app.close();
}

#[test]
fn impulso_ao_chegar_a_borda() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    to_the_end(&mut app);
    for _ in 0..3 {
        wheel(&mut app, -100.0);
    }
    rest(&app);
    let mut strength = 200.0;
    while strength > 1.0 {
        wheel(&mut app, strength);
        strength *= 0.85;
    }
    rest(&app);
    assert!(in_chapter(&app, FIRST), "the momentum opened another chapter");
    wheel(&mut app, 30.0);
    wait_chapter(&app, SECOND);
    app.close();
}

#[test]
fn fim_do_livro() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    for next in [SECOND, LAST] {
        to_the_end(&mut app);
        wheel(&mut app, 30.0);
        wait_chapter(&app, next);
    }
    to_the_end(&mut app);
    let end = rest(&app);
    for _ in 0..3 {
        wheel(&mut app, 120.0);
        assert_eq!(rest(&app), end);
    }
    assert!(in_chapter(&app, LAST));
    app.wait("document.querySelector('.alert') === null");
    wheel(&mut app, -40.0);
    assert!(rest(&app).1 < end.1);
    assert!(!on_screen(&app, PHRASE));
    wait_book(&app, "d.body.innerText.includes('convexidade')");
    app.close();
}

fn open_text(app: &mut App) {
    click_button(app, ".reader-bar", "Texto");
    app.wait("document.getElementById('book-mode') !== null");
}

fn choose(app: &mut App, id: &str, value: &str) {
    app.page.eval(&format!(
        "(e => {{ e.value = {}; e.dispatchEvent(new Event('change', {{ bubbles: true }})); }})(document.getElementById({}))",
        json!(value),
        json!(id)
    ));
}

fn choose_mode(app: &mut App, label: &str) {
    app.page.eval(&format!(
        "[...document.querySelectorAll('#book-mode label')].find(e => e.innerText.trim() === {}).querySelector('input').click()",
        json!(label)
    ));
}

fn in_pages(home: &Home) -> App {
    let mut app = ml_with_novel(home);
    open_text(&mut app);
    choose_mode(&mut app, "Páginas");
    app.escape();
    app.wait("document.querySelector('aside') === null");
    wait_book(&app, "f.getBoundingClientRect().width > innerWidth");
    rest(&app);
    app
}

fn page_width(app: &App) -> f64 {
    in_book(app, "f.parentElement.parentElement.getBoundingClientRect().width")
        .and_then(|width| width.as_f64())
        .expect("width")
}

fn momentum(app: &mut App, direction: f64) {
    let mut strength = 60.0;
    while strength > 1.0 {
        wheel(app, direction * strength);
        strength *= 0.85;
    }
}

// The first paragraph that starts on the screen; the rest of its text repeats along the chapter.
pub fn top_words(app: &App) -> String {
    let found = in_book(
        app,
        "(() => { const s = f.parentElement.parentElement.getBoundingClientRect(), o = f.getBoundingClientRect(); \
         const one = [...d.querySelectorAll('p')].find(p => { const c = p.getClientRects()[0]; \
         const x = c.x + o.x + 5, y = c.y + o.y; return x > s.left && x < s.right && y > s.top && y + 20 < s.bottom; }); \
         return one?.innerText.split(':')[0]; })()",
    );
    let words = found.and_then(|value| value.as_str().map(str::to_owned));
    words.expect("a paragraph on the screen")
}

#[test]
fn uma_pagina_por_gesto() {
    let _serial = serial();
    let home = Home::new();
    let mut app = in_pages(&home);
    let width = page_width(&app);
    let start = rest(&app);
    wheel(&mut app, 3.0);
    let short = rest(&app);
    assert!((short.0 - start.0 - width).abs() < 2.0, "{start:?} to {short:?}");
    momentum(&mut app, 1.0);
    let long = rest(&app);
    assert!((long.0 - short.0 - width).abs() < 2.0, "{short:?} to {long:?}");
    app.close();
}

#[test]
fn mudanca_de_direcao() {
    let _serial = serial();
    let home = Home::new();
    let mut app = in_pages(&home);
    let start = rest(&app);
    wheel(&mut app, 60.0);
    wheel(&mut app, 30.0);
    wheel(&mut app, -60.0);
    wheel(&mut app, -30.0);
    let back = rest(&app);
    assert!((back.0 - start.0).abs() < 2.0, "{start:?} to {back:?}");
    app.close();
}

fn underline_here(app: &mut App, home: &Home) -> String {
    for _ in 0..5 {
        wheel(app, 100.0);
    }
    rest(app);
    let marked = "Parágrafo 7 do capítulo 1";
    select(app, marked);
    app.key("u", "KeyU", 85, "u");
    wait_annotations(home, 1);
    wait_underlined(app, marked);
    marked.to_owned()
}

#[test]
fn trocar_de_modo_durante_a_leitura() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    let marked = underline_here(&mut app, &home);
    let here = top_words(&app);
    open_text(&mut app);
    app.screenshot("scroll-painel-texto");
    choose_mode(&mut app, "Páginas");
    wait_book(&app, "f.getBoundingClientRect().width > innerWidth");
    wait_on_screen(&app, &here);
    wait_underlined(&app, &marked);
    rest(&app);
    let there = top_words(&app);
    choose_mode(&mut app, "Rolagem contínua");
    wait_book(&app, "f.getBoundingClientRect().height > 2 * innerHeight");
    wait_on_screen(&app, &there);
    wait_underlined(&app, &marked);
    app.close();
}

#[test]
fn ajustar_durante_a_leitura() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    let marked = underline_here(&mut app, &home);
    let here = top_words(&app);
    open_text(&mut app);
    for width in ["560", "1200", "720"] {
        choose(&mut app, "book-width", width);
        wait_book(&app, &format!("getComputedStyle(d.body).maxWidth === '{width}px'"));
        wait_on_screen(&app, &here);
        wait_underlined(&app, &marked);
    }
    let line = "(p => parseFloat(getComputedStyle(p).lineHeight) / parseFloat(getComputedStyle(p).fontSize))(d.querySelector('p'))";
    for (spacing, ratio) in [("130", 1.3), ("210", 2.1)] {
        choose(&mut app, "book-spacing", spacing);
        wait_book(&app, &format!("Math.abs({line} - {ratio}) < 0.02"));
        wait_on_screen(&app, &here);
        wait_underlined(&app, &marked);
    }
    app.close();
}

#[test]
fn ajustes_mantidos() {
    let _serial = serial();
    let home = Home::new();
    let other = book(
        "Segundo Livro Sintético",
        AUTHOR,
        &[("Um", "<p>Outro texto sintético.</p>".to_owned())],
        Vec::new(),
    );
    let mut app = launch(&home, &[("um.epub", &novel()), ("dois.epub", &other)], "");
    study_library(&mut app, "ML");
    import(&mut app);
    open_book(&mut app, TITLE);
    open_text(&mut app);
    choose(&mut app, "book-width", "560");
    choose(&mut app, "book-spacing", "180");
    wait_book(&app, "getComputedStyle(d.body).maxWidth === '560px'");
    app.close();
    let mut app = relaunch(&home);
    open_library(&mut app, "ML");
    open_book(&mut app, "Segundo Livro Sintético");
    wait_book(
        &app,
        "getComputedStyle(d.body).maxWidth === '560px' && \
         Math.abs(parseFloat(getComputedStyle(d.querySelector('p')).lineHeight) / parseFloat(getComputedStyle(d.querySelector('p')).fontSize) - 1.8) < 0.02",
    );
    open_text(&mut app);
    app.wait("document.getElementById('book-width').value === '560' && document.getElementById('book-spacing').value === '180'");
    app.close();
}

#[test]
fn tabelas_codigo_e_formulas_cabem_nos_extremos_de_largura() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    app.key("t", "KeyT", 84, "t");
    app.wait("document.getElementById('toc') !== null");
    click_button(&mut app, "#toc", SECOND);
    wait_book(&app, "d.querySelector('table') !== null");
    app.escape();
    app.wait("document.querySelector('aside') === null");
    let outside = "(() => { const s = f.parentElement.parentElement, box = s.getBoundingClientRect(), found = []; \
         const paged = s.scrollWidth > 3 * s.clientWidth; \
         if (!paged && s.scrollWidth > s.clientWidth + 1) found.push(['scroll', s.scrollWidth, s.clientWidth]); \
         for (const name of ['table', 'pre', 'img', 'math']) { \
         for (const one of d.querySelector(name).getClientRects()) { const left = one.left + f.getBoundingClientRect().left; \
         if (!(one.width > 0) || one.width > box.width + 1 || (!paged && (left < box.left - 1 || left + one.width > box.right + 1))) \
         found.push([name, one.width, box.width]); } } return found; })()";
    for mode in ["Rolagem contínua", "Páginas"] {
        for (window, width) in [(1400, "1200"), (1400, "560"), (518, "1200"), (518, "560")] {
            app.page.call(
                "Emulation.setDeviceMetricsOverride",
                json!({ "width": window, "height": 600, "deviceScaleFactor": 1, "mobile": false }),
            );
            open_text(&mut app);
            choose_mode(&mut app, mode);
            choose(&mut app, "book-width", width);
            app.escape();
            app.wait("document.querySelector('aside') === null");
            rest(&app);
            assert_eq!(
                in_book(&app, outside),
                Some(json!([])),
                "{mode}, window {window}, text {width}"
            );
            app.screenshot(&format!("scroll-extremos-{window}-{width}-{}", mode.len()));
        }
    }
    app.close();
}

const BARS: &str = "[document.querySelector('nav') !== null, document.querySelector('.reader-bar') !== null]";

#[test]
fn entrar_e_sair_do_foco() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    for _ in 0..4 {
        wheel(&mut app, 100.0);
    }
    rest(&app);
    let here = top_words(&app);
    click_button(&mut app, ".reader-bar", "Sumário");
    app.wait("document.getElementById('toc') !== null");
    app.key("F11", "F11", 122, "");
    app.wait(&format!("{BARS}.every(shown => !shown)"));
    app.wait("document.querySelector('aside') === null");
    wait_on_screen(&app, &here);
    app.screenshot("scroll-foco");
    wheel(&mut app, 40.0);
    rest(&app);
    let there = top_words(&app);
    app.escape();
    app.wait(&format!("{BARS}.every(shown => shown)"));
    wait_on_screen(&app, &there);
    app.close();
}

#[test]
fn esc_sai_do_foco_sem_fechar_o_livro() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    click_button(&mut app, ".reader-bar", "Foco");
    app.wait(&format!("{BARS}.every(shown => !shown)"));
    app.wait("document.activeElement?.id === 'reader-frame'");
    app.escape();
    app.wait(&format!("{BARS}.every(shown => shown)"));
    app.wait("document.getElementById('reader-frame') !== null");
    app.key("F11", "F11", 122, "");
    app.wait(&format!("{BARS}.every(shown => !shown)"));
    app.key("F11", "F11", 122, "");
    app.wait(&format!("{BARS}.every(shown => shown)"));
    app.escape();
    app.wait("document.getElementById('shelf') !== null");
    app.close();
}

#[test]
fn abrir_um_painel_no_comeco_do_capitulo_nao_move_o_livro() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    let start = rest(&app);
    open_text(&mut app);
    assert!((rest(&app).1 - start.1).abs() < 1.0);
    app.escape();
    app.wait("document.querySelector('aside') === null");
    assert!((rest(&app).1 - start.1).abs() < 1.0);
    app.close();
}

#[test]
fn sair_logo_depois_de_rolar_guarda_a_posicao() {
    let _serial = serial();
    let home = Home::new();
    let mut app = ml_with_novel(&home);
    let start = rest(&app);
    wheel(&mut app, 700.0);
    wait_for("the scroll", || (moved(&app).1 >= start.1 + 699.0).then_some(()));
    app.escape();
    app.wait("document.getElementById('shelf') !== null");

    open_book(&mut app, TITLE);
    let back = rest(&app);
    assert!(
        (back.1 - start.1 - 700.0).abs() < 40.0,
        "left at {} px and came back to {} px",
        start.1 + 700.0,
        back.1
    );
    app.close();
}
