use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::harness::{App, Home, Session, wait_for};

const READER: &str = "http://livro.localhost";

pub fn picks(home: &Home, files: &[(&str, &[u8])]) -> std::path::PathBuf {
    let folder = home.path().join("epubs");
    std::fs::create_dir_all(&folder).expect("folder");
    let list: Vec<String> = files
        .iter()
        .map(|(name, content)| {
            let path = folder.join(name);
            std::fs::write(&path, content).expect("epub");
            path.display().to_string()
        })
        .collect();
    let picks = home.path().join("pick.txt");
    std::fs::write(&picks, list.join("\n")).expect("list");
    picks
}

pub fn launch(home: &Home, files: &[(&str, &[u8])], off: &str) -> App {
    let picks = picks(home, files);
    let mut command = home.command();
    command.env("BRAIN_TEST_PICK", picks).env("BRAIN_TEST_READER_OFF", off);
    App::spawn(home, command)
}

pub fn relaunch(home: &Home) -> App {
    App::launch(home)
}

pub fn study_library(app: &mut App, name: &str) {
    app.create_space(name);
    open_library(app, name);
}

pub fn open_library(app: &mut App, name: &str) {
    app.control('1');
    app.wait("document.getElementById('spaces') !== null");
    app.tab_to(name);
    app.enter();
    let started = std::time::Instant::now();
    while app.page.eval("document.getElementById('books') !== null") != serde_json::json!(true) {
        if started.elapsed() > std::time::Duration::from_secs(30) {
            // Another module key tells a lost Enter from a window that stopped drawing.
            app.control('2');
            std::thread::sleep(std::time::Duration::from_secs(2));
            let seen = app
                .page
                .eval("[document.querySelector('h1')?.innerText, document.visibilityState]");
            panic!("the space did not open; after Ctrl+2 the screen shows {seen}");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    app.control('l');
    app.wait("document.getElementById('shelf') !== null");
}

pub fn import(app: &mut App) {
    app.wait("document.activeElement?.id === 'add-books'");
    app.enter();
    app.wait_text("#import", "Importação encerrada");
}

pub fn open_book(app: &mut App, title: &str) {
    app.wait("document.getElementById('shelf') !== null");
    app.tab_to(title);
    app.enter();
    wait_opened(app);
}

pub fn wait_opened(app: &mut App) {
    app.wait("document.getElementById('reader-frame') !== null && document.getElementById('opening') === null");
    wait_book(app, "d.body.innerText.trim().length > 0");
    settle(app);
}

fn find_nodes(node: &Value, wanted: &dyn Fn(&Value) -> bool, found: &mut Vec<u64>) {
    if wanted(node)
        && let Some(id) = node["nodeId"].as_u64()
    {
        found.push(id);
    }
    for key in ["children", "shadowRoots"] {
        for child in node[key].as_array().into_iter().flatten() {
            find_nodes(child, wanted, found);
        }
    }
    if node["contentDocument"].is_object() {
        find_nodes(&node["contentDocument"], wanted, found);
    }
}

// The book lives in a closed shadow root, which only the debugging protocol can pierce.
fn on_nodes(app: &App, wanted: &dyn Fn(&Value) -> bool, function: &str) -> Vec<Value> {
    let Some(mut session) = app.target(READER) else {
        return Vec::new();
    };
    let tree = session.call("DOM.getDocument", json!({ "depth": -1, "pierce": true }));
    let mut nodes = Vec::new();
    find_nodes(&tree["root"], wanted, &mut nodes);
    nodes
        .into_iter()
        .filter_map(|node| call_on(&mut session, node, function))
        .collect()
}

fn call_on(session: &mut Session, node: u64, function: &str) -> Option<Value> {
    let object = session.try_call("DOM.resolveNode", json!({ "nodeId": node }))?;
    let params = json!({ "objectId": object["object"]["objectId"], "functionDeclaration": function,
        "returnByValue": true });
    let result = session.try_call("Runtime.callFunctionOn", params)?;
    let value = result["result"]["value"].clone();
    (!value.is_null()).then_some(value)
}

// `d` is the section document and `f` the frame that shows it.
pub fn in_book(app: &App, expression: &str) -> Option<Value> {
    let function = format!(
        "function() {{ const f = this, d = this.contentDocument; if (!d?.body) return null; return ({expression}); }}"
    );
    let frames = |node: &Value| node["nodeName"] == "IFRAME";
    on_nodes(app, &frames, &function).into_iter().next()
}

pub fn wait_book(app: &App, condition: &str) {
    wait_for(condition, || {
        (in_book(app, condition) == Some(json!(true))).then_some(())
    });
}

#[derive(Debug, Clone, Copy)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

fn areas(value: &Value) -> Vec<Area> {
    let number = |one: &Value| one.as_f64().unwrap_or_default();
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|area| Area {
            x: number(&area[0]),
            y: number(&area[1]),
            width: number(&area[2]),
            height: number(&area[3]),
        })
        .collect()
}

const RANGE: &str = "(text => { const w = d.createTreeWalker(d.body, 4); let n; while ((n = w.nextNode())) { \
                     const at = n.data.indexOf(text); if (at >= 0) { const r = d.createRange(); r.setStart(n, at); \
                     r.setEnd(n, at + text.length); return r; } } return null; })";

// Where a passage is drawn, in the coordinates of the reader page.
pub fn passage(app: &App, text: &str) -> Vec<Area> {
    let expression = format!(
        "(() => {{ const r = {RANGE}({}); if (!r) return null; const o = f.getBoundingClientRect(); \
         return [...r.getClientRects()].map(c => [c.x + o.x, c.y + o.y, c.width, c.height]); }})()",
        json!(text)
    );
    in_book(app, &expression).map(|value| areas(&value)).unwrap_or_default()
}

pub fn on_screen(app: &App, text: &str) -> bool {
    let expression = format!(
        "(() => {{ const r = {RANGE}({}); if (!r) return false; const o = f.getBoundingClientRect(), \
         s = f.parentElement.parentElement.getBoundingClientRect(), c = r.getClientRects()[0]; \
         const x = c.x + o.x + c.width / 2, y = c.y + o.y + c.height / 2; \
         return x > s.left && x < s.right && y > s.top && y < s.bottom; }})()",
        json!(text)
    );
    in_book(app, &expression) == Some(json!(true))
}

pub fn wait_on_screen(app: &App, text: &str) {
    wait_for(text, || on_screen(app, text).then_some(()));
}

// The first words visible on the page.
pub fn first_visible(app: &App) -> String {
    let expression = "(() => { const o = f.getBoundingClientRect(), \
        s = f.parentElement.parentElement.getBoundingClientRect(); \
        const w = d.createTreeWalker(d.body, 4); let n; const r = d.createRange(); \
        while ((n = w.nextNode())) for (let i = 0; i < n.length; i++) { if (!n.data[i].trim()) continue; \
        r.setStart(n, i); r.setEnd(n, i + 1); const c = r.getClientRects()[0]; if (!c) continue; \
        const x = c.x + o.x + c.width / 2, y = c.y + o.y + c.height / 2; \
        if (x > s.left && x < s.right && y > s.top && y < s.bottom) return n.data.slice(i, i + 40); } \
        return ''; })()";
    let found = in_book(app, expression).and_then(|value| value.as_str().map(str::to_owned));
    found.unwrap_or_default()
}

pub struct Drawn {
    pub style: String,
    pub areas: Vec<Area>,
}

pub fn drawn(app: &App) -> Vec<Drawn> {
    let marks = |node: &Value| {
        node["attributes"]
            .as_array()
            .is_some_and(|attributes| attributes.iter().any(|one| one == "data-style"))
    };
    let function = "function() { if (!this.isConnected) return null; return { style: this.getAttribute('data-style'), \
        areas: [...this.querySelectorAll('rect')].map(e => { const b = e.getBoundingClientRect(); \
        return [b.x, b.y, b.width, b.height]; }) }; }";
    on_nodes(app, &marks, function)
        .into_iter()
        .map(|value| Drawn {
            style: value["style"].as_str().unwrap_or_default().to_owned(),
            areas: areas(&value["areas"]),
        })
        .collect()
}

pub fn wait_drawn(app: &App, styles: &[&str]) {
    wait_for(&format!("the marks {styles:?}"), || {
        let mut found: Vec<String> = drawn(app).into_iter().map(|one| one.style).collect();
        found.sort();
        let mut wanted: Vec<&str> = styles.to_vec();
        wanted.sort_unstable();
        (found == wanted).then_some(())
    });
}

// Selects a passage the way a person does, by dragging the mouse over it.
pub fn select(app: &mut App, text: &str) {
    wait_on_screen(app, text);
    let lines = passage(app, text);
    let (first, last) = (lines[0], lines[lines.len() - 1]);
    let frame = app
        .page
        .eval("(r => [r.x, r.y])(document.getElementById('reader-frame').getBoundingClientRect())");
    let (left, top) = (frame[0].as_f64().expect("x"), frame[1].as_f64().expect("y"));
    let start = (left + first.x + 0.5, top + first.y + first.height / 2.0);
    let end = (left + last.x + last.width - 0.5, top + last.y + last.height / 2.0);
    app.mouse("mouseMoved", start.0, start.1, 0);
    app.mouse("mousePressed", start.0, start.1, 1);
    app.mouse("mouseMoved", f64::midpoint(start.0, end.0), end.1, 1);
    app.mouse("mouseMoved", end.0, end.1, 1);
    app.mouse("mouseReleased", end.0, end.1, 0);
    let started = Instant::now();
    loop {
        let shown = app
            .target(READER)
            .map(|mut reader| reader.eval("document.getElementById('toolbar')?.checkVisibility() === true"));
        if shown == Some(json!(true)) {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "no selection bar; selected {:?}, dragged {start:?} to {end:?}, lines {:?}",
            in_book(app, "d.getSelection().toString()"),
            passage(app, text),
        );
        thread::sleep(Duration::from_millis(50));
    }
}

// The browser hit-tests a new frame only once it has drawn it.
fn settle(app: &mut App) {
    let frames = "new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(true))))";
    app.page.eval(frames);
    if let Some(mut reader) = app.target(READER) {
        reader.eval(frames);
    }
}

pub fn count(home: &Home, sql: &str) -> i64 {
    home.sql().query_row(sql, [], |row| row.get(0)).expect("count")
}
