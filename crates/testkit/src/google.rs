use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

const FOLDER_MIME: &str = "application/vnd.google-apps.folder";

#[derive(Debug, Clone, Default)]
pub struct StoredFile {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub parents: Vec<String>,
    pub properties: BTreeMap<String, String>,
    pub content: Vec<u8>,
    pub created: u64,
    pub trashed: bool,
}

#[derive(Debug, Clone)]
pub struct Recorded {
    pub method: String,
    pub path: String,
    pub query: BTreeMap<String, String>,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

// A date alone ("2026-03-10") is a whole day; anything longer is an instant in UTC.
#[derive(Clone)]
struct CalendarEvent {
    title: String,
    start: String,
    end: String,
    cancelled: bool,
    changed: u64,
}

#[derive(Default)]
struct Agenda {
    calendars: Vec<(String, String)>,
    events: BTreeMap<(String, String), CalendarEvent>,
    changes: u64,
    expired_before: u64,
    dropped_pages: usize,
    unreachable: usize,
    garbled: Option<String>,
}

struct Session {
    metadata: Value,
    total: u64,
    received: Vec<u8>,
    done: Option<String>,
}

struct Grant {
    challenge: String,
    redirect_uri: String,
    scopes: Vec<String>,
}

struct Status {
    matching: String,
    status: u16,
    reason: String,
    retry_after: Option<String>,
    remaining: usize,
}

#[derive(Default)]
struct State {
    files: BTreeMap<String, StoredFile>,
    sessions: BTreeMap<String, Session>,
    codes: BTreeMap<String, Grant>,
    refresh: BTreeMap<String, Vec<String>>,
    access: BTreeMap<String, Vec<String>>,
    requests: Vec<Recorded>,
    statuses: Vec<Status>,
    sequence: u64,
    page_size: Option<usize>,
    quota: Option<u64>,
    granted: Option<Vec<String>>,
    deny: bool,
    wrong_state: bool,
    drops: Vec<usize>,
    truncate_next: Option<String>,
    corrupt_next: bool,
    hidden_checksums: usize,
    access_uses: Option<usize>,
    expired_sessions: usize,
    stale_listing: bool,
    revoke_status: Option<u16>,
    foreign_session: bool,
    agenda: Agenda,
}

pub struct FakeGoogle {
    port: u16,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for FakeGoogle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl FakeGoogle {
    pub fn start() -> Self {
        let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
            panic!("servidor falso sem porta");
        };
        let port = listener.local_addr().map(|address| address.port()).unwrap_or_default();
        assert!(listener.set_nonblocking(true).is_ok());
        let state = Arc::new(Mutex::new(State::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (shared, stopping) = (state.clone(), stop.clone());
        thread::spawn(move || {
            while !stopping.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let shared = shared.clone();
                        thread::spawn(move || serve(stream, &shared, port));
                    }
                    Err(_) => thread::sleep(Duration::from_millis(2)),
                }
            }
        });
        Self { port, state, stop }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn authorize(&self, url: &str) -> String {
        let query = url
            .split_once('?')
            .map(|(_, query)| parse_form(query))
            .unwrap_or_default();
        let get = |key: &str| query.get(key).cloned().unwrap_or_default();
        let mut state = lock(&self.state);
        let returned = if state.wrong_state {
            "outro".to_owned()
        } else {
            get("state")
        };
        let redirect = get("redirect_uri");
        if state.deny {
            return format!("{redirect}?error=access_denied&state={returned}");
        }
        state.sequence += 1;
        let code = format!("codigo-sentinela-{}", state.sequence);
        let scopes = state
            .granted
            .clone()
            .unwrap_or_else(|| get("scope").split(' ').map(str::to_owned).collect());
        let grant = Grant {
            challenge: get("code_challenge"),
            redirect_uri: redirect.clone(),
            scopes,
        };
        state.codes.insert(code.clone(), grant);
        format!("{redirect}?state={returned}&code={code}")
    }

    pub fn deny_consent(&self) {
        lock(&self.state).deny = true;
    }

    pub fn answer_wrong_state(&self) {
        lock(&self.state).wrong_state = true;
    }

    pub fn grant_only(&self, scopes: &[&str]) {
        lock(&self.state).granted = Some(scopes.iter().map(|scope| (*scope).to_owned()).collect());
    }

    // Revocation at Google drops every token the user gave to the project.
    pub fn revoke_all(&self) {
        let mut state = lock(&self.state);
        state.refresh.clear();
        state.access.clear();
    }

    pub fn expire_access_tokens(&self) {
        lock(&self.state).access.clear();
    }

    pub fn expire_access_token_after(&self, uses: usize) {
        lock(&self.state).access_uses = Some(uses);
    }

    pub fn fail_revocation(&self, status: u16) {
        lock(&self.state).revoke_status = Some(status);
    }

    pub fn respond(&self, matching: &str, status: u16, reason: &str, retry_after: Option<&str>, times: usize) {
        lock(&self.state).statuses.push(Status {
            matching: matching.to_owned(),
            status,
            reason: reason.to_owned(),
            retry_after: retry_after.map(str::to_owned),
            remaining: times,
        });
    }

    pub fn heal(&self) {
        let mut state = lock(&self.state);
        state.statuses.clear();
        state.drops.clear();
        state.quota = None;
    }

    pub fn drop_upload_after(&self, bytes: usize) {
        lock(&self.state).drops.push(bytes);
    }

    pub fn truncate_upload(&self, name_containing: &str) {
        lock(&self.state).truncate_next = Some(name_containing.to_owned());
    }

    pub fn corrupt_next_upload(&self) {
        lock(&self.state).corrupt_next = true;
    }

    pub fn hide_checksums(&self, responses: usize) {
        lock(&self.state).hidden_checksums = responses;
    }

    pub fn expire_sessions(&self, times: usize) {
        lock(&self.state).expired_sessions = times;
    }

    pub fn set_quota(&self, bytes: u64) {
        lock(&self.state).quota = Some(bytes);
    }

    pub fn set_page_size(&self, size: usize) {
        lock(&self.state).page_size = Some(size);
    }

    pub fn freeze_listing(&self) {
        lock(&self.state).stale_listing = true;
    }

    pub fn redirect_sessions_elsewhere(&self) {
        lock(&self.state).foreign_session = true;
    }

    pub fn files(&self) -> Vec<StoredFile> {
        lock(&self.state).files.values().cloned().collect()
    }

    pub fn insert(&self, mut file: StoredFile) -> String {
        let mut state = lock(&self.state);
        state.sequence += 1;
        if file.id.is_empty() {
            file.id = format!("arquivo-{}", state.sequence);
        }
        if file.created == 0 {
            file.created = state.sequence;
        }
        let id = file.id.clone();
        state.files.insert(id.clone(), file);
        id
    }

    pub fn update(&self, id: &str, change: impl FnOnce(&mut StoredFile)) {
        if let Some(file) = lock(&self.state).files.get_mut(id) {
            change(file);
        }
    }

    pub fn delete(&self, id: &str) {
        delete_tree(&mut lock(&self.state), id);
    }

    pub fn add_calendar(&self, id: &str, name: &str) {
        lock(&self.state)
            .agenda
            .calendars
            .push((id.to_owned(), name.to_owned()));
    }

    // Creating an event again moves or renames it.
    pub fn put_event(&self, calendar: &str, id: &str, title: &str, start: &str, end: &str) {
        let mut state = lock(&self.state);
        state.agenda.changes += 1;
        let event = CalendarEvent {
            title: title.to_owned(),
            start: start.to_owned(),
            end: end.to_owned(),
            cancelled: false,
            changed: state.agenda.changes,
        };
        state.agenda.events.insert((calendar.to_owned(), id.to_owned()), event);
    }

    pub fn cancel_event(&self, calendar: &str, id: &str) {
        let mut state = lock(&self.state);
        state.agenda.changes += 1;
        let changed = state.agenda.changes;
        if let Some(event) = state.agenda.events.get_mut(&(calendar.to_owned(), id.to_owned())) {
            event.cancelled = true;
            event.changed = changed;
        }
    }

    pub fn expire_sync_tokens(&self) {
        let mut state = lock(&self.state);
        state.agenda.changes += 1;
        state.agenda.expired_before = state.agenda.changes;
    }

    // The network goes away when a page after the first is asked for.
    pub fn drop_calendar_pages(&self, times: usize) {
        lock(&self.state).agenda.dropped_pages = times;
    }

    // Calendar requests get no answer at all, as without a network.
    pub fn drop_calendar(&self, times: usize) {
        lock(&self.state).agenda.unreachable = times;
    }

    pub fn garble_calendar(&self, body: &str) {
        lock(&self.state).agenda.garbled = Some(body.to_owned());
    }

    pub fn requests(&self) -> Vec<Recorded> {
        lock(&self.state).requests.clone()
    }

    pub fn issued_tokens(&self) -> Vec<String> {
        let state = lock(&self.state);
        state.access.keys().chain(state.refresh.keys()).cloned().collect()
    }
}

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn reply(status: u16, value: &Value) -> Reply {
    Reply {
        status,
        headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
        body: value.to_string().into_bytes(),
    }
}

fn empty(status: u16, headers: Vec<(String, String)>) -> Reply {
    Reply {
        status,
        headers,
        body: Vec::new(),
    }
}

fn error(status: u16, reason: &str) -> Reply {
    let body = json!({"error": {"code": status, "message": reason, "errors": [{"reason": reason}]}});
    reply(status, &body)
}

fn serve(stream: TcpStream, state: &Mutex<State>, port: u16) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Ok(clone) = stream.try_clone() else { return };
    let mut reader = BufReader::new(clone);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut parts = line.split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        return;
    };
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut headers = BTreeMap::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let length: usize = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let cut = {
        let mut state = lock(state);
        let upload = method == "PUT" && path.starts_with("/session/") && length > 0;
        (upload && !state.drops.is_empty()).then(|| state.drops.remove(0))
    };
    let mut body = vec![0; cut.map_or(length, |kept| kept.min(length))];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    let request = Recorded {
        method: method.to_owned(),
        path: path.to_owned(),
        query: parse_form(query),
        headers,
        body,
    };
    let answer = {
        let mut state = lock(state);
        state.requests.push(request.clone());
        let dropped = request.path.starts_with("/calendar/")
            && request.query.contains_key("pageToken")
            && state.agenda.dropped_pages > 0;
        if request.path.starts_with("/calendar/") && state.agenda.unreachable > 0 {
            state.agenda.unreachable -= 1;
            None
        } else if dropped {
            state.agenda.dropped_pages -= 1;
            None
        } else if cut.is_some() {
            keep_partial(&mut state, &request);
            None
        } else {
            Some(route(&mut state, &request, port))
        }
    };
    let mut stream = stream;
    if let Some(answer) = answer {
        let mut head = format!("HTTP/1.1 {} X\r\nConnection: close\r\n", answer.status);
        for (name, value) in &answer.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str(&format!("Content-Length: {}\r\n\r\n", answer.body.len()));
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&answer.body);
        let _ = stream.flush();
    }
    let _ = stream.shutdown(Shutdown::Both);
}

fn keep_partial(state: &mut State, request: &Recorded) {
    let name = request.path.trim_start_matches("/session/");
    let Some(session) = state.sessions.get_mut(name) else {
        return;
    };
    let start = range_start(request.headers.get("content-range"));
    if start == Some(session.received.len() as u64) {
        session.received.extend_from_slice(&request.body);
    }
}

fn range_start(header: Option<&String>) -> Option<u64> {
    header?.strip_prefix("bytes ")?.split('-').next()?.parse().ok()
}

fn route(state: &mut State, request: &Recorded, port: u16) -> Reply {
    let line = format!("{} {}", request.method, request.path);
    let forced = state
        .statuses
        .iter_mut()
        .find(|status| status.remaining > 0 && line.starts_with(&status.matching));
    if let Some(status) = forced {
        status.remaining -= 1;
        let mut answer = error(status.status, &status.reason);
        if let Some(after) = &status.retry_after {
            answer.headers.push(("Retry-After".to_owned(), after.clone()));
        }
        return answer;
    }
    match (request.method.as_str(), request.path.as_str()) {
        ("POST", "/token") => token(state, request),
        ("POST", "/revoke") => revoke(state, request),
        _ if request.path.starts_with("/calendar/v3/") => match authorized(state, request, "/auth/calendar.readonly") {
            Err(answer) => answer,
            Ok(()) => calendar(state, request),
        },
        _ => match authorized(state, request, "/auth/drive.file") {
            Err(answer) => answer,
            Ok(()) => drive(state, request, port),
        },
    }
}

fn token(state: &mut State, request: &Recorded) -> Reply {
    let form = parse_form(&String::from_utf8_lossy(&request.body));
    let get = |key: &str| form.get(key).cloned().unwrap_or_default();
    let invalid = || reply(400, &json!({"error": "invalid_grant", "error_description": "negado"}));
    let (scopes, refresh) = match get("grant_type").as_str() {
        "authorization_code" => {
            let Some(grant) = state.codes.remove(&get("code")) else {
                return invalid();
            };
            let challenge = base64url(&Sha256::digest(get("code_verifier").as_bytes()));
            if challenge != grant.challenge || get("redirect_uri") != grant.redirect_uri {
                return invalid();
            }
            state.sequence += 1;
            let refresh = format!("renovacao-sentinela-{}", state.sequence);
            state.refresh.insert(refresh.clone(), grant.scopes.clone());
            (grant.scopes, Some(refresh))
        }
        "refresh_token" => match state.refresh.get(&get("refresh_token")) {
            Some(scopes) => (scopes.clone(), None),
            None => return invalid(),
        },
        _ => return reply(400, &json!({"error": "unsupported_grant_type"})),
    };
    state.sequence += 1;
    let access = format!("acesso-sentinela-{}", state.sequence);
    state.access.insert(access.clone(), scopes.clone());
    let mut body = json!({"access_token": access, "expires_in": 3599, "scope": scopes.join(" "),
        "token_type": "Bearer"});
    if let Some(refresh) = refresh {
        body["refresh_token"] = Value::String(refresh);
    }
    reply(200, &body)
}

fn revoke(state: &mut State, request: &Recorded) -> Reply {
    if let Some(status) = state.revoke_status {
        return error(status, "backendError");
    }
    let form = parse_form(&String::from_utf8_lossy(&request.body));
    let token = form.get("token").cloned().unwrap_or_default();
    if !state.refresh.contains_key(&token) && !state.access.contains_key(&token) {
        return reply(400, &json!({"error": "invalid_token"}));
    }
    state.refresh.clear();
    state.access.clear();
    empty(200, Vec::new())
}

fn authorized(state: &mut State, request: &Recorded, needed: &str) -> Result<(), Reply> {
    if let Some(uses) = state.access_uses {
        if uses == 0 {
            state.access.clear();
            state.access_uses = None;
        } else {
            state.access_uses = Some(uses - 1);
        }
    }
    let token = request
        .headers
        .get("authorization")
        .and_then(|value| value.strip_prefix("Bearer "));
    match token.and_then(|token| state.access.get(token)) {
        None => Err(error(401, "authError")),
        Some(scopes) if scopes.iter().any(|scope| scope.ends_with(needed)) => Ok(()),
        Some(_) => Err(error(403, "insufficientPermissions")),
    }
}

fn drive(state: &mut State, request: &Recorded, port: u16) -> Reply {
    let path = request.path.as_str();
    if let Some(name) = path.strip_prefix("/session/") {
        return upload(state, request, name);
    }
    if path == "/upload/drive/v3/files" && request.method == "POST" {
        return initiate(state, request, port);
    }
    if path == "/drive/v3/files" {
        return match request.method.as_str() {
            "GET" => list(state, request),
            "POST" => create(state, &request.body),
            _ => error(400, "badRequest"),
        };
    }
    let Some(id) = path.strip_prefix("/drive/v3/files/") else {
        return error(404, "notFound");
    };
    if !state.files.contains_key(id) {
        return error(404, "notFound");
    }
    match request.method.as_str() {
        "GET" if request.query.get("alt").map(String::as_str) == Some("media") => download(state, request, id),
        "GET" => reply(200, &describe(state, id)),
        "DELETE" => {
            delete_tree(state, id);
            empty(204, Vec::new())
        }
        "PATCH" => {
            let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            if let (Some(file), Some(changed)) = (state.files.get_mut(id), body["appProperties"].as_object()) {
                file.properties.extend(strings(changed));
            }
            reply(200, &describe(state, id))
        }
        _ => error(400, "badRequest"),
    }
}

fn moment(value: &str) -> Value {
    match value.len() {
        10 => json!({ "date": value }),
        _ => json!({ "dateTime": value, "timeZone": "America/Sao_Paulo" }),
    }
}

// Carries what a client has no use for, so that keeping it shows.
fn occurrence(id: &str, event: &CalendarEvent) -> Value {
    if event.cancelled {
        return json!({ "id": id, "status": "cancelled" });
    }
    json!({ "id": id, "status": "confirmed", "summary": event.title,
        "description": "<b>descricao-sentinela</b>", "attendees": [{ "email": "pessoa-sentinela@exemplo.invalid" }],
        "start": moment(&event.start), "end": moment(&event.end) })
}

fn page(state: &State, request: &Recorded, items: &[Value]) -> (Value, bool) {
    let asked: usize = request
        .query
        .get("maxResults")
        .and_then(|size| size.parse().ok())
        .unwrap_or(250);
    let size = state.page_size.map_or(asked, |limit| limit.min(asked)).max(1);
    let start: usize = request
        .query
        .get("pageToken")
        .and_then(|token| token.parse().ok())
        .unwrap_or(0);
    let shown: Vec<&Value> = items.iter().skip(start).take(size).collect();
    let mut body = json!({ "items": shown });
    let more = start + size < items.len();
    if more {
        body["nextPageToken"] = Value::String((start + size).to_string());
    }
    (body, more)
}

fn calendar(state: &mut State, request: &Recorded) -> Reply {
    if request.method != "GET" {
        return error(400, "badRequest");
    }
    if let Some(garbled) = state.agenda.garbled.take() {
        return Reply {
            status: 200,
            headers: Vec::new(),
            body: garbled.into_bytes(),
        };
    }
    let path = request.path.trim_start_matches("/calendar/v3/");
    let parts: Vec<String> = path.split('/').map(decode).collect();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let known = |id: &str| state.agenda.calendars.iter().any(|(held, _)| held == id);
    match parts.as_slice() {
        ["users", "me", "calendarList"] => {
            let items: Vec<Value> = state
                .agenda
                .calendars
                .iter()
                .map(|(id, name)| json!({ "id": id, "summary": name }))
                .collect();
            reply(200, &page(state, request, &items).0)
        }
        ["calendars", calendar, "events"] if known(calendar) => events(state, request, calendar),
        ["calendars", calendar, "events", id] if known(calendar) => {
            let key = ((*calendar).to_owned(), (*id).to_owned());
            match state.agenda.events.get(&key) {
                Some(event) => reply(200, &occurrence(id, event)),
                None => error(404, "notFound"),
            }
        }
        _ => error(404, "notFound"),
    }
}

fn events(state: &State, request: &Recorded, calendar: &str) -> Reply {
    let query = |key: &str| request.query.get(key).map(String::as_str);
    let token = query("syncToken");
    let window = (query("timeMin"), query("timeMax"));
    let unsupported = token.is_some() && (window != (None, None) || query("showDeleted") == Some("false"));
    if query("singleEvents") != Some("true") || unsupported {
        return error(400, "badRequest");
    }
    let since = match token {
        None => None,
        Some(token) => match token.strip_prefix("sync-").and_then(|n| n.parse::<u64>().ok()) {
            Some(since) if since >= state.agenda.expired_before => Some(since),
            _ => return error(410, "fullSyncRequired"),
        },
    };
    let items: Vec<Value> = state
        .agenda
        .events
        .iter()
        .filter(|((held, _), _)| held == calendar)
        .filter(|(_, event)| match since {
            Some(since) => event.changed > since,
            None => {
                let after = window.0.is_none_or(|from| event.end.as_str() > from);
                let before = window.1.is_none_or(|until| event.start.as_str() < until);
                !event.cancelled && after && before
            }
        })
        .map(|((_, id), event)| occurrence(id, event))
        .collect();
    let (mut body, more) = page(state, request, &items);
    if !more {
        body["nextSyncToken"] = Value::String(format!("sync-{}", state.agenda.changes));
    }
    reply(200, &body)
}

fn strings(object: &Map<String, Value>) -> impl Iterator<Item = (String, String)> + '_ {
    object
        .iter()
        .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
}

fn delete_tree(state: &mut State, id: &str) {
    let mut pending = vec![id.to_owned()];
    while let Some(id) = pending.pop() {
        state.files.remove(&id);
        let children = state.files.values().filter(|file| file.parents.contains(&id));
        pending.extend(children.map(|file| file.id.clone()));
    }
}

fn trashed(state: &State, file: &StoredFile) -> bool {
    file.trashed
        || file
            .parents
            .iter()
            .any(|parent| state.files.get(parent).is_some_and(|parent| parent.trashed))
}

fn describe(state: &mut State, id: &str) -> Value {
    let hide = state.hidden_checksums > 0;
    let Some(file) = state.files.get(id).cloned() else {
        return Value::Null;
    };
    let mut value = json!({
        "id": file.id,
        "name": file.name,
        "mimeType": file.mime,
        "parents": file.parents,
        "appProperties": file.properties,
        "createdTime": format!("2026-01-01T00:{:02}:{:02}.000Z", file.created / 60 % 60, file.created % 60),
        "trashed": trashed(state, &file),
    });
    if file.mime != FOLDER_MIME {
        value["size"] = Value::String(file.content.len().to_string());
        if hide {
            state.hidden_checksums -= 1;
        } else {
            value["sha256Checksum"] = Value::String(hex(&Sha256::digest(&file.content)));
        }
    }
    value
}

fn matches(state: &State, file: &StoredFile, query: &str) -> bool {
    let joined = query.replace("' and value='", "' value='");
    joined.split(" and ").all(|term| {
        let quoted: Vec<&str> = term.split('\'').skip(1).step_by(2).collect();
        if term.starts_with("appProperties has") {
            quoted.len() == 2 && file.properties.get(quoted[0]).map(String::as_str) == Some(quoted[1])
        } else if term == "trashed = false" {
            !trashed(state, file)
        } else if term.starts_with("mimeType =") {
            quoted.first() == Some(&file.mime.as_str())
        } else {
            false
        }
    })
}

fn list(state: &mut State, request: &Recorded) -> Reply {
    let query = request.query.get("q").cloned().unwrap_or_default();
    let ids: Vec<String> = if state.stale_listing {
        Vec::new()
    } else {
        state
            .files
            .values()
            .filter(|file| matches(state, file, &query))
            .map(|file| file.id.clone())
            .collect()
    };
    let asked: usize = request
        .query
        .get("pageSize")
        .and_then(|size| size.parse().ok())
        .unwrap_or(100);
    let size = state.page_size.map_or(asked, |limit| limit.min(asked)).max(1);
    let start: usize = request
        .query
        .get("pageToken")
        .and_then(|token| token.parse().ok())
        .unwrap_or(0);
    let files: Vec<Value> = ids
        .iter()
        .skip(start)
        .take(size)
        .map(|id| describe(state, id))
        .collect();
    let mut body = json!({"files": files, "incompleteSearch": false});
    if start + size < ids.len() {
        body["nextPageToken"] = Value::String((start + size).to_string());
    }
    reply(200, &body)
}

fn new_file(state: &mut State, metadata: &Value, content: Vec<u8>) -> Result<String, Reply> {
    let parents: Vec<String> = metadata["parents"]
        .as_array()
        .map(|all| all.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default();
    if parents.iter().any(|parent| !state.files.contains_key(parent)) {
        return Err(error(404, "notFound"));
    }
    state.sequence += 1;
    let id = format!("arquivo-{}", state.sequence);
    let file = StoredFile {
        id: id.clone(),
        name: metadata["name"].as_str().unwrap_or_default().to_owned(),
        mime: metadata["mimeType"]
            .as_str()
            .unwrap_or("application/octet-stream")
            .to_owned(),
        parents,
        properties: metadata["appProperties"]
            .as_object()
            .map(|object| strings(object).collect())
            .unwrap_or_default(),
        content,
        created: state.sequence,
        trashed: false,
    };
    state.files.insert(id.clone(), file);
    Ok(id)
}

fn create(state: &mut State, body: &[u8]) -> Reply {
    let metadata: Value = serde_json::from_slice(body).unwrap_or_default();
    match new_file(state, &metadata, Vec::new()) {
        Ok(id) => reply(200, &describe(state, &id)),
        Err(answer) => answer,
    }
}

fn used(state: &State) -> u64 {
    state.files.values().map(|file| file.content.len() as u64).sum()
}

fn initiate(state: &mut State, request: &Recorded, port: u16) -> Reply {
    let metadata: Value = serde_json::from_slice(&request.body).unwrap_or_default();
    let total: u64 = request
        .headers
        .get("x-upload-content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    if state.quota.is_some_and(|quota| used(state) + total > quota) {
        return error(403, "storageQuotaExceeded");
    }
    let parents = metadata["parents"].as_array().cloned().unwrap_or_default();
    if parents
        .iter()
        .filter_map(Value::as_str)
        .any(|parent| !state.files.contains_key(parent))
    {
        return error(404, "notFound");
    }
    state.sequence += 1;
    let name = format!("sessao-{}", state.sequence);
    let location = if state.foreign_session {
        format!("http://127.0.0.2:{port}/session/{name}")
    } else {
        format!("http://127.0.0.1:{port}/session/{name}")
    };
    state.sessions.insert(
        name,
        Session {
            metadata,
            total,
            received: Vec::new(),
            done: None,
        },
    );
    empty(200, vec![("Location".to_owned(), location)])
}

fn upload(state: &mut State, request: &Recorded, name: &str) -> Reply {
    if state.expired_sessions > 0 && !request.body.is_empty() {
        state.expired_sessions -= 1;
        state.sessions.remove(name);
    }
    let Some(mut session) = state.sessions.remove(name) else {
        return error(404, "notFound");
    };
    let status_only = request
        .headers
        .get("content-range")
        .is_some_and(|range| range.starts_with("bytes */"));
    if session.done.is_none() {
        if !status_only {
            let start = range_start(request.headers.get("content-range")).unwrap_or(0);
            if start != session.received.len() as u64 {
                let answer = incomplete(&session);
                state.sessions.insert(name.to_owned(), session);
                return answer;
            }
            session.received.extend_from_slice(&request.body);
        }
        if session.received.len() as u64 >= session.total && (!status_only || session.total == 0) {
            let mut content = session.received.clone();
            let name = session.metadata["name"].as_str().unwrap_or_default();
            if state.truncate_next.as_ref().is_some_and(|part| name.contains(part)) {
                state.truncate_next = None;
                content.truncate(content.len() / 2);
            }
            if std::mem::take(&mut state.corrupt_next)
                && let Some(first) = content.first_mut()
            {
                *first ^= 1;
            }
            if state
                .quota
                .is_some_and(|quota| used(state) + content.len() as u64 > quota)
            {
                return error(403, "storageQuotaExceeded");
            }
            match new_file(state, &session.metadata, content) {
                Ok(id) => session.done = Some(id),
                Err(answer) => return answer,
            }
        }
    }
    let answer = match &session.done {
        Some(id) => reply(200, &describe(state, &id.clone())),
        None => incomplete(&session),
    };
    state.sessions.insert(name.to_owned(), session);
    answer
}

fn incomplete(session: &Session) -> Reply {
    let headers = match session.received.len() {
        0 => Vec::new(),
        count => vec![("Range".to_owned(), format!("bytes=0-{}", count - 1))],
    };
    empty(308, headers)
}

fn download(state: &mut State, request: &Recorded, id: &str) -> Reply {
    let content = state.files.get(id).map(|file| file.content.clone()).unwrap_or_default();
    let range = request
        .headers
        .get("range")
        .and_then(|value| value.strip_prefix("bytes="))
        .and_then(|value| value.split_once('-'));
    let Some((first, last)) = range else {
        return Reply {
            status: 200,
            headers: Vec::new(),
            body: content,
        };
    };
    let first: usize = first.parse().unwrap_or(0);
    let last: usize = last.parse().unwrap_or(usize::MAX - 1);
    if first >= content.len() {
        return error(416, "requestedRangeNotSatisfiable");
    }
    let end = last.saturating_add(1).min(content.len());
    Reply {
        status: 206,
        headers: Vec::new(),
        body: content[first..end].to_vec(),
    }
}

fn parse_form(text: &str) -> BTreeMap<String, String> {
    let pairs: BTreeSet<&str> = text.split('&').filter(|pair| !pair.is_empty()).collect();
    pairs
        .into_iter()
        .filter_map(|pair| pair.split_once('='))
        .map(|(key, value)| (decode(key), decode(value)))
        .collect()
}

fn decode(part: &str) -> String {
    let bytes = part.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let escaped = (bytes[index] == b'%')
            .then(|| part.get(index + 1..index + 3))
            .flatten()
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match escaped {
            Some(byte) => {
                out.push(byte);
                index += 3;
            }
            None => {
                out.push(if bytes[index] == b'+' { b' ' } else { bytes[index] });
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let mut group = [0; 4];
        group[1..=chunk.len()].copy_from_slice(chunk);
        let value = u32::from_be_bytes(group);
        for index in 0..=chunk.len() {
            out.push(char::from(ALPHABET[(value >> (18 - 6 * index) & 63) as usize]));
        }
    }
    out
}
