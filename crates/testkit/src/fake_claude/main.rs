use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const SUCCESS: &str = r#"{"type":"result","subtype":"success","is_error":false,"result":"ok"}"#;

enum Json {
    Text(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
    Other,
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(fields) => fields.iter().find(|(name, _)| name == key).map(|(_, value)| value),
            _ => None,
        }
    }

    fn text(&self) -> &str {
        match self {
            Json::Text(text) => text,
            _ => "",
        }
    }
}

struct Parser<'a>(std::iter::Peekable<std::str::Chars<'a>>);

impl Parser<'_> {
    fn peek(&mut self) -> Option<char> {
        while self.0.peek().is_some_and(|c| c.is_whitespace()) {
            self.0.next();
        }
        self.0.peek().copied()
    }

    fn string(&mut self) -> String {
        self.0.next();
        let mut out = String::new();
        while let Some(c) = self.0.next() {
            match c {
                '"' => break,
                '\\' => match self.0.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('u') => {
                        let hex: String = self.0.by_ref().take(4).collect();
                        let code = u32::from_str_radix(&hex, 16).unwrap_or(0);
                        out.push(char::from_u32(code).unwrap_or('?'));
                    }
                    Some(other) => out.push(other),
                    None => break,
                },
                other => out.push(other),
            }
        }
        out
    }

    fn value(&mut self) -> Json {
        match self.peek() {
            Some('"') => Json::Text(self.string()),
            Some(open @ ('{' | '[')) => {
                self.0.next();
                let close = if open == '{' { '}' } else { ']' };
                let (mut fields, mut items) = (Vec::new(), Vec::new());
                loop {
                    match self.peek() {
                        Some(c) if c == close => {
                            self.0.next();
                            break;
                        }
                        Some(',') => {
                            self.0.next();
                        }
                        None => break,
                        _ if open == '{' => {
                            let name = self.string();
                            self.peek();
                            self.0.next();
                            fields.push((name, self.value()));
                        }
                        _ => items.push(self.value()),
                    }
                }
                if open == '{' {
                    Json::Object(fields)
                } else {
                    Json::List(items)
                }
            }
            _ => {
                while self.0.peek().is_some_and(|c| !",}]".contains(*c)) {
                    self.0.next();
                }
                Json::Other
            }
        }
    }
}

fn after<'a>(arguments: &'a [String], flag: &str) -> Option<&'a str> {
    let at = arguments.iter().position(|argument| argument == flag)?;
    arguments.get(at + 1).map(String::as_str)
}

struct Server {
    command: String,
    arguments: Vec<String>,
    environment: Vec<(String, String)>,
}

fn server(arguments: &[String]) -> Option<Server> {
    let text = fs::read_to_string(after(arguments, "--mcp-config")?).ok()?;
    let config = Parser(text.chars().peekable()).value();
    let Json::Object(servers) = config.get("mcpServers")? else {
        return None;
    };
    let entry = &servers.first()?.1;
    let arguments = match entry.get("args") {
        Some(Json::List(items)) => items.iter().map(|item| item.text().to_owned()).collect(),
        _ => Vec::new(),
    };
    let environment = match entry.get("env") {
        Some(Json::Object(fields)) => fields.iter().map(|(k, v)| (k.clone(), v.text().to_owned())).collect(),
        _ => Vec::new(),
    };
    Some(Server {
        command: entry.get("command")?.text().to_owned(),
        arguments,
        environment,
    })
}

fn talk(folder: &Path, server: &Server) {
    let mut child = Command::new(&server.command)
        .args(&server.arguments)
        .envs(server.environment.iter().cloned())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("mcp server");
    let mut input = child.stdin.take().expect("stdin");
    let mut output = BufReader::new(child.stdout.take().expect("stdout"));
    let hello = [
        r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"fake","version":"1"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
    ];
    let requests = fs::read_to_string(folder.join("requests")).unwrap_or_default();
    let mut responses = String::new();
    for line in hello
        .into_iter()
        .chain(requests.lines().filter(|line| !line.is_empty()))
    {
        writeln!(input, "{line}").expect("write");
        input.flush().expect("flush");
        if line.contains("\"id\":") {
            let mut answer = String::new();
            output.read_line(&mut answer).expect("read");
            responses.push_str(&answer);
        }
    }
    drop(input);
    let _ = child.wait();
    fs::write(folder.join("responses"), responses).expect("responses");
}

fn sleeper(folder: &Path, depth: u32) -> Command {
    let mut command = Command::new(env::current_exe().expect("self"));
    command.arg("--sleeper").arg(folder).arg(depth.to_string());
    command
}

fn sleep_holding(folder: &Path, depth: u32) {
    let file = fs::File::create(folder.join(format!("alive-{depth}"))).expect("lock file");
    file.lock().expect("lock");
    if depth > 1 {
        let _ = sleeper(folder, depth - 1).spawn();
    }
    fs::write(folder.join(format!("started-{depth}")), []).expect("marker");
    thread::sleep(Duration::from_secs(120));
}

fn wait_for(path: PathBuf) {
    let started = Instant::now();
    while !path.exists() && started.elapsed() < Duration::from_secs(30) {
        thread::sleep(Duration::from_millis(5));
    }
}

fn record(folder: &Path, arguments: &[String]) {
    fs::write(folder.join("args"), arguments.join("\u{1f}")).expect("args");
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).expect("stdin");
    fs::write(folder.join("stdin"), input).expect("stdin record");
    let current = env::current_dir().expect("cwd");
    let entries = fs::read_dir(&current).expect("list").count();
    fs::write(folder.join("cwd"), format!("{}\n{entries}", current.display())).expect("cwd record");
    let environment: Vec<String> = env::vars().map(|(name, value)| format!("{name}={value}")).collect();
    fs::write(folder.join("env"), environment.join("\n")).expect("env");
    for (flag, name) in [("--mcp-config", "mcp.json"), ("--settings", "settings.json")] {
        if let Some(path) = after(arguments, flag) {
            let _ = fs::copy(path, folder.join(name));
        }
    }
}

// "fail_from" runs out of quota from that model call on; "fail_at" garbles only that one.
fn fail_on_request(folder: &Path) {
    let asked = |name: &str| {
        fs::read_to_string(folder.join(name))
            .ok()?
            .trim()
            .parse::<usize>()
            .ok()
    };
    let call = fs::read_to_string(folder.join("model-calls"))
        .unwrap_or_default()
        .len()
        + 1;
    fs::write(folder.join("model-calls"), "x".repeat(call)).expect("model calls");
    if asked("fail_from").is_some_and(|from| call >= from) {
        println!(r#"{{"type":"result","subtype":"success","is_error":true,"api_error_status":429}}"#);
        std::process::exit(0);
    }
    if asked("fail_at") == Some(call) {
        println!("not json");
        std::process::exit(0);
    }
}

fn told(folder: &Path, name: &str) -> String {
    fs::read_to_string(folder.join(name)).expect(name).trim().to_owned()
}

// Stands in front of a real CLI, turning its single result into the event stream and the request telemetry.
// Both go to the test over loopback, so nothing about the account is written to disk.
fn tee(folder: &Path, mut arguments: Vec<String>) -> ! {
    if let Some(format) = arguments.iter().position(|argument| argument == "--output-format") {
        arguments[format + 1] = "stream-json".into();
    }
    arguments.extend(["--verbose".into(), "--include-hook-events".into()]);
    let collector = format!("http://127.0.0.1:{}", told(folder, "telemetry_port"));
    let mut child = Command::new(told(folder, "real"))
        .args(&arguments)
        .env("CLAUDE_CODE_ENABLE_TELEMETRY", "1")
        .env("OTEL_LOGS_EXPORTER", "otlp")
        .env("OTEL_EXPORTER_OTLP_PROTOCOL", "http/json")
        .env("OTEL_EXPORTER_OTLP_ENDPOINT", collector)
        .env("OTEL_LOG_RAW_API_BODIES", "1")
        .env("OTEL_LOGS_EXPORT_INTERVAL", "200")
        .env("NO_PROXY", "127.0.0.1")
        .stdout(Stdio::piped())
        .spawn()
        .expect("real cli");
    let port: u16 = told(folder, "events_port").parse().expect("port");
    let mut events = std::net::TcpStream::connect(("127.0.0.1", port)).expect("events");
    let mut result = String::new();
    for line in BufReader::new(child.stdout.take().expect("stdout")).lines() {
        let line = line.expect("line");
        writeln!(events, "{line}").expect("forward");
        if line.starts_with('{') && line.contains(r#""type":"result""#) {
            result = line;
        }
    }
    let status = child.wait().expect("wait");
    println!("{result}");
    std::process::exit(status.code().unwrap_or(1));
}

// The commands of the provider check, none of which calls a model.
fn check(folder: &Path, arguments: &[String]) -> ! {
    let asked = arguments.join(" ");
    let mut calls = fs::read_to_string(folder.join("calls")).unwrap_or_default();
    calls.push_str(&asked);
    calls.push('\n');
    fs::write(folder.join("calls"), calls).expect("calls");
    if env::var_os("ANTHROPIC_API_KEY").is_some() {
        std::process::exit(9);
    }
    let answer = match arguments.first().map(String::as_str) {
        Some("--version") => "version",
        Some("--help") => "help",
        _ => "auth",
    };
    println!("{}", told(folder, answer));
    std::process::exit(0);
}

fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    if arguments.first().is_some_and(|first| first == "--sleeper") {
        let depth = arguments[2].parse().expect("depth");
        return sleep_holding(Path::new(&arguments[1]), depth);
    }
    let folder = PathBuf::from(env::var_os("FAKE_CLAUDE_DIR").expect("FAKE_CLAUDE_DIR"));
    let plan = fs::read_to_string(folder.join("plan")).expect("plan");
    if plan.trim() == "tee" {
        tee(&folder, arguments);
    }
    let asks = arguments
        .first()
        .is_some_and(|first| ["--version", "--help", "auth"].contains(&first.as_str()));
    if plan.trim() == "check" || (asks && folder.join("version").exists()) {
        check(&folder, &arguments);
    }
    record(&folder, &arguments);
    fail_on_request(&folder);
    let mut plan = plan.splitn(2, ' ');
    let mode = plan.next().unwrap_or_default();
    let code: i32 = plan.next().and_then(|code| code.trim().parse().ok()).unwrap_or(0);
    let answer = fs::read(folder.join("stdout")).unwrap_or_else(|_| SUCCESS.as_bytes().to_vec());
    match mode {
        "hang" => {
            let _ = sleeper(&folder, 2).spawn();
            wait_for(folder.join("started-1"));
            fs::write(folder.join("hanging"), []).expect("marker");
            thread::sleep(Duration::from_secs(120));
        }
        "leave_child" => {
            let _ = sleeper(&folder, 2).spawn();
            wait_for(folder.join("started-1"));
        }
        "flood" => {
            let block = vec![b'x'; 64 * 1024];
            let mut out = std::io::stdout();
            while out.write_all(&block).is_ok() {}
        }
        "propose" => {
            if let Some(server) = server(&arguments) {
                if let Some((_, receipt)) = server.environment.iter().find(|(name, _)| name == "RSB_RECEIPT") {
                    fs::write(receipt, []).expect("receipt");
                }
            }
        }
        "mcp" => {
            if let Some(server) = server(&arguments) {
                talk(&folder, &server);
            }
            if folder.join("wait").exists() {
                wait_for(folder.join("release"));
            }
        }
        _ => {}
    }
    eprint!("{}", fs::read_to_string(folder.join("stderr")).unwrap_or_default());
    std::io::stdout().write_all(&answer).expect("stdout");
    std::process::exit(code);
}
