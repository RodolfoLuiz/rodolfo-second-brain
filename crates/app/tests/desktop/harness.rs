use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};
use tempfile::TempDir;
use tungstenite::{Message, WebSocket};

const TIMEOUT: Duration = Duration::from_secs(30);
const CTRL: u32 = 2;
const SHIFT: u32 = 8;
const RELEASE: Duration = Duration::from_secs(15);

pub fn window_lock() -> File {
    // The leftovers check moves the temporary folder, and the lock must stay one per machine.
    let folder = std::env::var_os("BRAIN_TEST_LOCK_FOLDER").map_or_else(std::env::temp_dir, PathBuf::from);
    let path = folder.join("rodolfo-second-brain-window-tests.lock");
    let options = OpenOptions::new().create(true).truncate(false).write(true).open(path);
    options.expect("lock file")
}

// One window at a time on the whole machine, so no suite covers or unfocuses another's window.
pub fn serial() -> (MutexGuard<'static, ()>, File) {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let file = window_lock();
    file.lock().expect("window lock");
    (guard, file)
}

pub fn wait_for<T>(what: &str, mut probe: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = probe() {
            return found;
        }
        assert!(start.elapsed() < TIMEOUT, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(50));
    }
}

// WebView2 outlives the app by a moment and keeps files of its folder open.
pub fn remove_folder(folder: &Path, patience: Duration) -> std::io::Result<()> {
    let start = Instant::now();
    loop {
        match std::fs::remove_dir_all(folder) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                if start.elapsed() >= patience {
                    return Err(error);
                }
                thread::sleep(Duration::from_millis(100));
            }
            _ => return Ok(()),
        }
    }
}

pub struct Home {
    folder: TempDir,
}

impl Drop for Home {
    fn drop(&mut self) {
        if let Err(error) = remove_folder(self.path(), RELEASE)
            && !thread::panicking()
        {
            panic!("{} was not removed: {error}", self.path().display());
        }
    }
}

impl Home {
    pub fn new() -> Self {
        Self {
            folder: tempfile::tempdir().expect("tempdir"),
        }
    }

    pub fn path(&self) -> &Path {
        self.folder.path()
    }

    pub fn database(&self) -> PathBuf {
        self.path().join("data").join("brain.db")
    }

    pub fn sql(&self) -> rusqlite::Connection {
        let connection = rusqlite::Connection::open(self.database()).expect("database");
        connection.busy_timeout(Duration::from_secs(5)).expect("timeout");
        connection
    }

    pub fn text(&self, sql: &str) -> Option<String> {
        self.sql().query_row(sql, [], |row| row.get(0)).ok()
    }

    pub fn logs(&self) -> String {
        let entries = std::fs::read_dir(self.path().join("logs")).expect("logs");
        entries
            .map(|entry| entry.expect("entry").path())
            .flat_map(|path| match std::fs::read_dir(&path) {
                Ok(inner) => inner.map(|entry| entry.expect("entry").path()).collect(),
                Err(_) => vec![path],
            })
            .map(|path| std::fs::read_to_string(path).expect("log"))
            .collect()
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rodolfo-second-brain"));
        command.arg("--home").arg(self.path()).env("BRAIN_TEST_DEBUG_PORT", "1");
        command.env("BRAIN_TEST_MEMORY_VAULT", "1");
        // No window test may reach the Claude Code of this machine.
        command.env("BRAIN_TEST_CLAUDE", self.path().join("fake").join("claude.exe"));
        // Nor the hub the search model comes from.
        command.env("BRAIN_TEST_MODEL_ORIGIN", "http://127.0.0.1:1");
        command
    }
}

pub struct Session {
    socket: WebSocket<TcpStream>,
    next: u64,
}

impl Session {
    fn connect(url: &str) -> Self {
        let address = url.trim_start_matches("ws://").split('/').next().expect("address");
        let stream = TcpStream::connect(address).expect("debugging port");
        stream.set_read_timeout(Some(TIMEOUT)).expect("timeout");
        let (socket, _) = tungstenite::client(url, stream).expect("websocket");
        Self { socket, next: 0 }
    }

    pub fn call(&mut self, method: &str, params: Value) -> Value {
        let reply = self.exchange(method, params);
        assert!(reply["error"].is_null(), "{method}: {}", reply["error"]);
        reply["result"].clone()
    }

    pub fn post(&mut self, method: &str, params: Value) {
        self.next += 1;
        let request = json!({ "id": self.next, "method": method, "params": params });
        self.socket.send(Message::text(request.to_string())).expect("send");
    }

    // For nodes that may vanish between two calls, while the page turns.
    pub fn try_call(&mut self, method: &str, params: Value) -> Option<Value> {
        let reply = self.exchange(method, params);
        reply["error"].is_null().then(|| reply["result"].clone())
    }

    fn exchange(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let request = json!({ "id": self.next, "method": method, "params": params });
        self.socket.send(Message::text(request.to_string())).expect("send");
        loop {
            let message = self.socket.read().expect("read");
            let Message::Text(text) = message else { continue };
            let reply: Value = serde_json::from_str(&text).expect("json");
            if reply["id"] == json!(self.next) {
                return reply;
            }
        }
    }

    pub fn eval(&mut self, expression: &str) -> Value {
        let params = json!({ "expression": expression, "returnByValue": true, "awaitPromise": true });
        let result = self.call("Runtime.evaluate", params);
        assert!(result["exceptionDetails"].is_null(), "{expression}: {result}");
        result["result"]["value"].clone()
    }
}

fn targets(port: u16) -> Vec<Value> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("debugging port");
    stream.set_read_timeout(Some(Duration::from_secs(5))).expect("timeout");
    let request = format!("GET /json/list HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).expect("request");
    let mut response = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(count) => response.extend_from_slice(&chunk[..count]),
        }
        let text = String::from_utf8_lossy(&response);
        if let Some(list) = text
            .split_once("\r\n\r\n")
            .and_then(|(_, body)| serde_json::from_str(body).ok())
        {
            return list;
        }
    }
    panic!("no target list: {}", String::from_utf8_lossy(&response));
}

fn session(port: u16, prefix: &str) -> Option<Session> {
    let found = targets(port)
        .into_iter()
        .find(|target| target["url"].as_str().is_some_and(|url| url.starts_with(prefix)))?;
    let mut session = Session::connect(found["webSocketDebuggerUrl"].as_str()?);
    session.call("Runtime.enable", json!({}));
    Some(session)
}

fn attach(announced: &Path) -> (u16, Session) {
    let port = wait_for("the debugging port", || {
        let text = std::fs::read_to_string(announced).ok()?;
        text.lines().next()?.parse().ok()
    });
    let mut page = wait_for("the window", || session(port, "http://dioxus.index.html"));
    // Tells a click from outside, by whoever is using the computer, from a defect.
    page.eval(
        "window.outside = []; for (const type of ['pointerdown', 'blur', 'focus']) addEventListener(type, \
          e => outside.push(type + ' ' + (e.target.id || e.target.nodeName || 'window')), true); 0",
    );
    (port, page)
}

// Only the processes this app started, asked while its own id cannot be reused.
pub fn successors(parent: u32) -> Vec<u32> {
    let filter = format!("ParentProcessId={parent} AND Name='rodolfo-second-brain.exe'");
    let script = format!("(Get-CimInstance Win32_Process -Filter \"{filter}\").ProcessId");
    let shell = Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output();
    let listed = String::from_utf8_lossy(&shell.expect("powershell").stdout).into_owned();
    listed.split_whitespace().filter_map(|id| id.parse().ok()).collect()
}

fn kill(pid: u32) {
    let _ = Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).output();
}

fn alive(pid: u32) -> bool {
    let filter = format!("PID eq {pid}");
    let listed = Command::new("tasklist").args(["/NH", "/FI", &filter]).output();
    let listed = listed.expect("tasklist").stdout;
    String::from_utf8_lossy(&listed).contains("rodolfo-second-brain")
}

pub struct App {
    child: Child,
    // The process the app started itself after a restore; the test owns it too.
    successor: Option<u32>,
    // The process asked to restart, while the new one is not followed yet.
    restarting: Option<u32>,
    port: u16,
    pub page: Session,
    frame: Option<Session>,
}

impl App {
    pub fn launch(home: &Home) -> Self {
        Self::spawn(home, home.command())
    }

    pub fn spawn(home: &Home, mut command: Command) -> Self {
        let announced = home.path().join("webview").join("EBWebView").join("DevToolsActivePort");
        let _ = std::fs::remove_file(&announced);
        let child = command.spawn().expect("app");
        let (port, page) = attach(&announced);
        let app = Self {
            child,
            successor: None,
            restarting: None,
            port,
            page,
            frame: None,
        };
        app.settled()
    }

    fn settled(mut self) -> Self {
        let app = &mut self;
        app.wait("document.querySelector('.page, .note-head') !== null");
        // The browser drops keys sent before the first paint.
        app.wait("performance.getEntriesByType('paint').length > 0");
        self
    }

    // Runs what makes the app start itself again, and follows the new process.
    pub fn relaunched(mut self, home: &Home, confirm: impl FnOnce(&mut Self)) -> Self {
        let announced = home.path().join("webview").join("EBWebView").join("DevToolsActivePort");
        let _ = std::fs::remove_file(&announced);
        let parent = self.pid();
        self.restarting = Some(parent);
        confirm(&mut self);
        wait_for("the old process to leave", || self.exited().then_some(()));
        let successor = wait_for("the new process", || successors(parent).first().copied());
        self.successor = Some(successor);
        (self.port, self.page) = attach(&announced);
        self.frame = None;
        self.restarting = None;
        self.settled()
    }

    pub fn ready(home: &Home) -> Self {
        let mut app = Self::launch(home);
        app.wait("document.activeElement?.tagName === 'INPUT'");
        app
    }

    pub fn target(&self, prefix: &str) -> Option<Session> {
        session(self.port, prefix)
    }

    pub fn pid(&self) -> u32 {
        self.successor.unwrap_or_else(|| self.child.id())
    }

    pub fn wait(&mut self, condition: &str) {
        let start = Instant::now();
        while self.page.eval(condition) != json!(true) {
            if start.elapsed() >= TIMEOUT {
                let seen = self.page.eval(
                    "[document.visibilityState, document.hasFocus(), document.activeElement?.outerHTML.slice(0, 120), \
                     document.querySelector('main')?.innerText.slice(0, 400), document.getElementById('new-space')?.value, window.outside?.slice(-12)]",
                );
                panic!("timed out waiting for {condition}; seen {seen}");
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn text(&mut self, selector: &str) -> String {
        let script = format!("document.querySelector({})?.innerText ?? ''", json!(selector));
        self.page.eval(&script).as_str().unwrap_or_default().to_owned()
    }

    pub fn wait_text(&mut self, selector: &str, part: &str) {
        let script = format!(
            "(document.querySelector({})?.innerText ?? '').includes({})",
            json!(selector),
            json!(part)
        );
        self.wait(&script);
    }

    fn dispatch(&mut self, key: &str, code: &str, virtual_key: u32, text: &str, modifiers: u32) {
        let mut down = json!({ "type": "rawKeyDown", "key": key, "code": code, "modifiers": modifiers,
            "windowsVirtualKeyCode": virtual_key });
        if !text.is_empty() {
            down["type"] = json!("keyDown");
            down["text"] = json!(text);
        }
        self.page.call("Input.dispatchKeyEvent", down);
        let up = json!({ "type": "keyUp", "key": key, "code": code, "modifiers": modifiers,
            "windowsVirtualKeyCode": virtual_key });
        self.page.call("Input.dispatchKeyEvent", up);
    }

    pub fn enter(&mut self) {
        self.dispatch("Enter", "Enter", 13, "\r", 0);
    }

    // For an Enter that closes the window: the page may be gone before it answers.
    pub fn enter_and_leave(&mut self) {
        let down = json!({ "type": "keyDown", "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13,
            "text": "\r" });
        self.page.post("Input.dispatchKeyEvent", down);
    }

    pub fn tab(&mut self) {
        self.dispatch("Tab", "Tab", 9, "", 0);
    }

    pub fn back_tab(&mut self) {
        self.dispatch("Tab", "Tab", 9, "", SHIFT);
    }

    pub fn escape(&mut self) {
        self.dispatch("Escape", "Escape", 27, "", 0);
    }

    pub fn control(&mut self, key: char) {
        let upper = key.to_ascii_uppercase();
        let code = if key.is_ascii_digit() {
            format!("Digit{key}")
        } else {
            format!("Key{upper}")
        };
        self.dispatch(&key.to_string(), &code, u32::from(upper), "", CTRL);
    }

    pub fn control_enter(&mut self) {
        self.dispatch("Enter", "Enter", 13, "", CTRL);
    }

    pub fn key(&mut self, key: &str, code: &str, virtual_key: u32, text: &str) {
        self.dispatch(key, code, virtual_key, text, 0);
    }

    pub fn mouse(&mut self, kind: &str, x: f64, y: f64, held: u32) {
        let button = if kind == "mouseMoved" && held == 0 {
            "none"
        } else {
            "left"
        };
        let params = json!({ "type": kind, "x": x, "y": y, "button": button, "buttons": held, "clickCount": 1 });
        self.page.call("Input.dispatchMouseEvent", params);
    }

    pub fn click(&mut self, x: f64, y: f64) {
        self.mouse("mouseMoved", x, y, 0);
        self.mouse("mousePressed", x, y, 1);
        self.mouse("mouseReleased", x, y, 0);
    }

    pub fn type_text(&mut self, text: &str) {
        self.page.call("Input.insertText", json!({ "text": text }));
    }

    pub fn tab_to(&mut self, label: &str) {
        let script = format!(
            "(e => (e.getAttribute('aria-label') || e.innerText || '').trim())(document.activeElement) === {}",
            json!(label)
        );
        let focused = "document.activeElement?.outerHTML";
        let started = Instant::now();
        // Keys can be swallowed for a moment while the editor frame takes focus, so time bounds this.
        while started.elapsed() < Duration::from_secs(10) {
            let before = self.page.eval(focused);
            if self.page.eval(&script) == json!(true) {
                return;
            }
            self.tab();
            if self.page.eval(focused) == before {
                thread::sleep(Duration::from_millis(50));
            }
        }
        let seen = self.page.eval("[document.activeElement?.outerHTML.slice(0, 80), document.visibilityState, document.hasFocus(), innerWidth, innerHeight]");
        panic!("{label} is not reachable with Tab: {seen}");
    }

    pub fn frame(&mut self) -> &mut Session {
        if self.frame.is_none() {
            let port = self.port;
            self.frame = Some(wait_for("the editor frame", || {
                session(port, "http://editor.localhost")
            }));
        }
        self.frame.as_mut().expect("frame")
    }

    pub fn wait_frame(&mut self, condition: &str) {
        let frame = self.frame();
        wait_for(condition, || (frame.eval(condition) == json!(true)).then_some(()));
    }

    pub fn editor_text(&mut self) -> String {
        let script = "[...document.querySelectorAll('.cm-line')].map(line => line.textContent).join('\\n')";
        self.frame().eval(script).as_str().unwrap_or_default().to_owned()
    }

    pub fn wait_editor(&mut self) {
        self.wait("!document.getElementById('editor-frame').hidden && document.activeElement?.id === 'editor-frame'");
        self.wait_frame("document.activeElement?.classList.contains('cm-content') === true");
    }

    pub fn create_space(&mut self, name: &str) {
        self.wait("document.activeElement?.id === 'new-space'");
        self.type_text(name);
        self.enter();
        self.wait_text("#spaces", name);
    }

    pub fn open_space(&mut self, name: &str) {
        self.wait("document.getElementById('spaces') !== null");
        self.tab_to(name);
        self.enter();
        self.wait("document.activeElement?.id === 'new-note'");
    }

    pub fn create_note(&mut self, title: &str) {
        self.wait("document.activeElement?.id === 'new-note'");
        self.type_text(title);
        self.enter();
        self.wait(&format!(
            "document.getElementById('note-title')?.value === {}",
            json!(title)
        ));
        self.wait_editor();
    }

    pub fn back_to_space(&mut self) {
        self.escape();
        self.wait("document.activeElement?.id === 'new-note'");
    }

    pub fn open_note(&mut self, title: &str) {
        self.control('p');
        self.wait("document.activeElement?.id === 'quick-open'");
        self.type_text(title);
        self.wait_text("#found", title);
        self.enter();
        self.wait(&format!(
            "document.getElementById('note-title')?.value === {}",
            json!(title)
        ));
        self.wait_editor();
    }

    pub fn wait_saved(&mut self) {
        self.wait_text("#status", "Salvo");
    }

    pub fn screenshot(&mut self, name: &str) {
        let Some(folder) = std::env::var_os("BRAIN_TEST_SHOTS") else {
            return;
        };
        thread::sleep(Duration::from_millis(350));
        let shot = self.page.call("Page.captureScreenshot", json!({ "format": "png" }));
        let bytes = BASE64_STANDARD
            .decode(shot["data"].as_str().expect("data"))
            .expect("base64");
        std::fs::write(Path::new(&folder).join(format!("{name}.png")), bytes).expect("screenshot");
    }

    // Without /F, taskkill posts WM_CLOSE: the same path as the window's close button.
    pub fn ask_to_close(&mut self) {
        let status = Command::new("taskkill")
            .args(["/PID", &self.pid().to_string()])
            .stdout(std::process::Stdio::null())
            .status()
            .expect("taskkill");
        assert!(status.success());
    }

    pub fn exited(&mut self) -> bool {
        match self.successor {
            Some(pid) => !alive(pid),
            None => self.child.try_wait().expect("wait").is_some(),
        }
    }

    pub fn close(mut self) {
        self.ask_to_close();
        let start = Instant::now();
        while !self.exited() {
            assert!(start.elapsed() < TIMEOUT, "the window did not close");
            thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(pid) = self.successor.filter(|pid| alive(*pid)) {
            kill(pid);
        }
        for pid in self.restarting.map(successors).unwrap_or_default() {
            kill(pid);
        }
    }
}
