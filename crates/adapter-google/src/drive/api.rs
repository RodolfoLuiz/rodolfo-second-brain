use std::sync::Arc;
use std::thread;
use std::time::Duration;

use backup::StoreError;
use kernel::{Clock, Sha256};
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc2822;

use crate::encode::{form, percent};
use crate::http::{Http, JSON_LIMIT, Reply};
use crate::{AuthError, Cancellation, Feature, GoogleAuth};

pub(super) const APP_QUERY: &str = "appProperties has { key='rsbApp' and value='backup' } and trashed = false";
pub(super) const APP_PROPERTY: (&str, &str) = ("rsbApp", "backup");
pub(super) const KEY_PROPERTY: &str = "rsbKey";
pub(super) const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
pub(super) const FIELDS: &str = "id,mimeType,size,sha256Checksum,createdTime,trashed,appProperties";

const MAX_RETRIES: u32 = 5;
const MAX_OFFLINE_RETRIES: u32 = 3;
const MAX_BACKOFF: u64 = 64;
const MAX_RETRY_AFTER: Duration = Duration::from_secs(300);
const MAX_PAGES: usize = 1000;
const SLICE: Duration = Duration::from_millis(100);

pub trait Wait: Send + Sync {
    fn wait(&self, duration: Duration);
}

#[derive(Debug, Clone, Default)]
pub struct ThreadWait {
    cancel: Cancellation,
}

impl ThreadWait {
    pub fn new(cancel: Cancellation) -> Self {
        Self { cancel }
    }
}

impl Wait for ThreadWait {
    fn wait(&self, duration: Duration) {
        let mut left = duration;
        while !left.is_zero() && !self.cancel.is_cancelled() {
            let step = left.min(SLICE);
            thread::sleep(step);
            left -= step;
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Remote {
    pub id: String,
    pub key: String,
    pub size: Option<u64>,
    pub sha256: Option<Sha256>,
    pub created: String,
    pub trashed: bool,
    pub properties: Value,
}

impl Remote {
    pub fn parse(value: &Value) -> Option<Self> {
        let text = |key: &str| value.get(key).and_then(Value::as_str);
        let properties = value.get("appProperties").cloned().unwrap_or_default();
        Some(Self {
            id: text("id")?.to_owned(),
            key: properties[KEY_PROPERTY].as_str().unwrap_or_default().to_owned(),
            size: text("size").and_then(|size| size.parse().ok()),
            sha256: text("sha256Checksum").and_then(|sum| sum.parse().ok()),
            created: text("createdTime").unwrap_or_default().to_owned(),
            trashed: value["trashed"].as_bool().unwrap_or(false),
            properties,
        })
    }
}

pub(super) enum Fault {
    Retry { error: StoreError, after: Option<Duration> },
    Unauthorized,
    Fatal(StoreError),
}

#[derive(Default)]
pub(super) struct Backoff {
    attempts: u32,
}

impl Backoff {
    pub fn reset(&mut self) {
        self.attempts = 0;
    }

    pub fn pause(&mut self, wait: &dyn Wait, error: StoreError, after: Option<Duration>) -> Result<(), StoreError> {
        let limit = match error {
            StoreError::Unavailable => MAX_OFFLINE_RETRIES,
            _ => MAX_RETRIES,
        };
        if self.attempts >= limit || after.is_some_and(|after| after > MAX_RETRY_AFTER) {
            return Err(error);
        }
        let base = Duration::from_secs((1_u64 << self.attempts).min(MAX_BACKOFF));
        let mut bytes = [0; 2];
        let _ = getrandom::fill(&mut bytes);
        let jitter = Duration::from_millis(u64::from(u16::from_le_bytes(bytes)) % 1000);
        wait.wait((base + jitter).max(after.unwrap_or_default()));
        self.attempts += 1;
        Ok(())
    }
}

pub(super) struct Call<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: Option<&'a [u8]>,
    pub limit: u64,
}

impl<'a> Call<'a> {
    pub fn new(method: &'a str, url: &'a str) -> Self {
        Self {
            method,
            url,
            headers: &[],
            body: None,
            limit: JSON_LIMIT,
        }
    }
}

#[derive(Clone)]
pub(super) struct Api {
    pub auth: GoogleAuth,
    pub clock: Arc<dyn Clock>,
    pub wait: Arc<dyn Wait>,
    http: Http,
}

pub(super) fn proceed(cancel: Option<&Cancellation>) -> Result<(), StoreError> {
    match cancel {
        Some(cancel) if cancel.is_cancelled() => Err(StoreError::Failed("envio cancelado".to_owned())),
        _ => Ok(()),
    }
}

impl Api {
    pub fn new(auth: GoogleAuth, clock: Arc<dyn Clock>, wait: Arc<dyn Wait>) -> Self {
        let http = Http::new(auth.endpoints().secure);
        Self {
            auth,
            clock,
            wait,
            http,
        }
    }

    pub fn once(&self, call: &Call<'_>) -> Result<Reply, Fault> {
        let token = self.auth.access_token(Feature::Backup).map_err(|error| match error {
            AuthError::Unavailable => Fault::Retry {
                error: StoreError::Unavailable,
                after: None,
            },
            AuthError::Transient => Fault::Retry {
                error: StoreError::Transient,
                after: None,
            },
            AuthError::NotConnected | AuthError::Reconnect => Fault::Fatal(StoreError::Disconnected),
            AuthError::Vault => Fault::Fatal(StoreError::Failed(error.to_string())),
            _ => Fault::Fatal(StoreError::Denied),
        })?;
        let bearer = format!("Bearer {}", token.expose());
        let mut headers = vec![("Authorization", bearer.as_str())];
        headers.extend_from_slice(call.headers);
        let reply = self
            .http
            .send(call.method, call.url, &headers, call.body, call.limit)
            .map_err(|_| Fault::Retry {
                error: StoreError::Unavailable,
                after: None,
            })?;
        let retry = || Fault::Retry {
            error: StoreError::Transient,
            after: reply.retry_after.as_deref().and_then(|value| self.retry_after(value)),
        };
        match reply.status {
            200..=299 | 308 | 404 | 410 | 416 => Ok(reply),
            401 => {
                self.auth.invalidate(Feature::Backup);
                Err(Fault::Unauthorized)
            }
            429 | 500..=599 => Err(retry()),
            403 => Err(match reason(&reply).as_str() {
                "rateLimitExceeded" | "userRateLimitExceeded" => retry(),
                "dailyLimitExceeded" => Fault::Fatal(StoreError::Transient),
                "storageQuotaExceeded" => Fault::Fatal(StoreError::Full),
                _ => Fault::Fatal(StoreError::Denied),
            }),
            status => Err(Fault::Fatal(unexpected(status))),
        }
    }

    pub fn call(&self, call: &Call<'_>, cancel: Option<&Cancellation>) -> Result<Reply, StoreError> {
        let mut backoff = Backoff::default();
        let mut renewed = false;
        loop {
            proceed(cancel)?;
            match self.once(call) {
                Ok(reply) => return Ok(reply),
                Err(Fault::Retry { error, after }) => backoff.pause(&*self.wait, error, after)?,
                Err(Fault::Unauthorized) if !renewed => renewed = true,
                Err(Fault::Unauthorized) => return Err(StoreError::Disconnected),
                Err(Fault::Fatal(error)) => return Err(error),
            }
        }
    }

    fn retry_after(&self, value: &str) -> Option<Duration> {
        if let Ok(seconds) = value.trim().parse() {
            return Some(Duration::from_secs(seconds));
        }
        let at = OffsetDateTime::parse(value.trim(), &Rfc2822).ok()?;
        (at - self.clock.now_utc()).try_into().ok()
    }

    pub fn search(&self, query: &str, cancel: Option<&Cancellation>) -> Result<Vec<Remote>, StoreError> {
        let mut found = Vec::new();
        let mut page = String::new();
        for _ in 0..MAX_PAGES {
            let mut pairs = vec![
                ("q", query),
                ("spaces", "drive"),
                ("pageSize", "1000"),
                (
                    "fields",
                    "nextPageToken,incompleteSearch,files(id,mimeType,size,sha256Checksum,createdTime,trashed,appProperties)",
                ),
            ];
            if !page.is_empty() {
                pairs.push(("pageToken", &page));
            }
            let url = format!("{}?{}", self.auth.endpoints().files, form(&pairs));
            let body = success(&self.call(&Call::new("GET", &url), cancel)?)?;
            if body["incompleteSearch"].as_bool() == Some(true) {
                return Err(StoreError::Transient);
            }
            let files = body["files"].as_array().ok_or_else(invalid)?;
            found.extend(files.iter().filter_map(Remote::parse));
            match body["nextPageToken"].as_str() {
                Some(next) => page = next.to_owned(),
                None => return Ok(found),
            }
        }
        Err(invalid())
    }

    fn file_url(&self, id: &str) -> String {
        format!("{}/{}", self.auth.endpoints().files, percent(id))
    }

    pub fn get(&self, id: &str, cancel: Option<&Cancellation>) -> Result<Option<Remote>, StoreError> {
        let url = format!("{}?{}", self.file_url(id), form(&[("fields", FIELDS)]));
        let reply = self.call(&Call::new("GET", &url), cancel)?;
        if reply.status == 404 {
            return Ok(None);
        }
        Ok(Some(Remote::parse(&success(&reply)?).ok_or_else(invalid)?))
    }

    pub fn create(&self, metadata: &Value, cancel: Option<&Cancellation>) -> Result<Remote, StoreError> {
        let url = format!("{}?{}", self.auth.endpoints().files, form(&[("fields", FIELDS)]));
        let body = metadata.to_string();
        let call = Call {
            headers: &[("Content-Type", "application/json; charset=UTF-8")],
            body: Some(body.as_bytes()),
            ..Call::new("POST", &url)
        };
        Remote::parse(&success(&self.call(&call, cancel)?)?).ok_or_else(invalid)
    }

    pub fn update(&self, id: &str, metadata: &Value) -> Result<bool, StoreError> {
        let url = self.file_url(id);
        let body = metadata.to_string();
        let call = Call {
            headers: &[("Content-Type", "application/json; charset=UTF-8")],
            body: Some(body.as_bytes()),
            ..Call::new("PATCH", &url)
        };
        let reply = self.call(&call, None)?;
        if reply.status == 404 {
            return Ok(false);
        }
        success(&reply).map(|_| true)
    }

    // Deletion is permanent: callers only pass ids of files that carry the metadata of this app.
    pub fn delete(&self, id: &str) -> Result<(), StoreError> {
        let url = self.file_url(id);
        let reply = self.call(&Call::new("DELETE", &url), None)?;
        match reply.status {
            200 | 204 | 404 => Ok(()),
            status => Err(unexpected(status)),
        }
    }

    pub fn delete_once(&self, id: &str) {
        let url = self.file_url(id);
        let _ = self.once(&Call::new("DELETE", &url));
    }

    pub fn download(
        &self,
        id: &str,
        offset: u64,
        buffer: &mut [u8],
        cancel: Option<&Cancellation>,
    ) -> Result<Option<usize>, StoreError> {
        if buffer.is_empty() {
            return Ok(Some(0));
        }
        let url = format!("{}?alt=media", self.file_url(id));
        let range = format!("bytes={offset}-{}", offset.saturating_add(buffer.len() as u64 - 1));
        let call = Call {
            headers: &[("Range", range.as_str())],
            limit: buffer.len() as u64,
            ..Call::new("GET", &url)
        };
        let reply = self.call(&call, cancel)?;
        match reply.status {
            404 => return Ok(None),
            416 => return Ok(Some(0)),
            206 if !reply.overflow => {}
            200 if offset == 0 => {}
            status => return Err(unexpected(status)),
        }
        buffer[..reply.body.len()].copy_from_slice(&reply.body);
        Ok(Some(reply.body.len()))
    }
}

fn reason(reply: &Reply) -> String {
    let body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    body["error"]["errors"][0]["reason"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

pub(super) fn success(reply: &Reply) -> Result<Value, StoreError> {
    if !(200..=299).contains(&reply.status) {
        return Err(unexpected(reply.status));
    }
    if reply.overflow {
        return Err(invalid());
    }
    serde_json::from_slice(&reply.body).map_err(|_| invalid())
}

// The text of a response is never repeated: it is not ours and may echo what was sent.
pub(super) fn unexpected(status: u16) -> StoreError {
    StoreError::Failed(format!("o Google Drive respondeu {status}"))
}

pub(super) fn invalid() -> StoreError {
    StoreError::Failed("resposta inválida do Google Drive".to_owned())
}
