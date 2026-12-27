use std::collections::BTreeMap;
use std::sync::Arc;

use classes::{Calendar, CalendarError, CalendarSource, Delta, Occurrence, Window};
use kernel::Clock;
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::encode::{form, percent};
use crate::http::{Http, JSON_LIMIT, Reply};
use crate::retry::{Backoff, MAX_OFFLINE_RETRIES, MAX_RETRIES, retry_after};
use crate::{AuthError, Cancellation, Feature, GoogleAuth, Wait};

const MAX_PAGES: usize = 1000;
const TITLE_CHARS: usize = 500;
// Only what the app keeps is asked for.
const EVENT: &str = "id,status,summary,start,end";
const CALENDARS: &str = "nextPageToken,items(id,summary,summaryOverride,deleted)";

enum Answer {
    Body(Value),
    Missing,
    Gone,
}

#[derive(Clone)]
pub struct GoogleCalendar {
    auth: GoogleAuth,
    clock: Arc<dyn Clock>,
    wait: Arc<dyn Wait>,
    cancel: Cancellation,
    http: Http,
}

impl GoogleCalendar {
    pub fn new(auth: GoogleAuth, clock: Arc<dyn Clock>, wait: Arc<dyn Wait>, cancel: Cancellation) -> Self {
        let http = Http::new(auth.endpoints().secure);
        Self {
            auth,
            clock,
            wait,
            cancel,
            http,
        }
    }

    // The only request made to the calendar: nothing here can change it.
    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Answer, CalendarError> {
        let url = format!("{}/{path}?{}", self.auth.endpoints().calendar, form(query));
        let mut backoff = Backoff::default();
        let mut renewed = false;
        loop {
            if self.cancel.is_cancelled() {
                return Err(CalendarError::Unavailable);
            }
            let (limit, after) = match self.auth.access_token(Feature::Calendar) {
                Ok(token) => {
                    let bearer = format!("Bearer {}", token.expose());
                    let headers = [("Authorization", bearer.as_str())];
                    match self.http.send("GET", &url, &headers, None, JSON_LIMIT) {
                        Err(_) => (MAX_OFFLINE_RETRIES, None),
                        Ok(reply) => match reply.status {
                            200 => return body(&reply).map(Answer::Body),
                            401 if !renewed => {
                                renewed = true;
                                self.auth.invalidate(Feature::Calendar);
                                continue;
                            }
                            401 => return Err(CalendarError::ReconnectRequired),
                            404 => return Ok(Answer::Missing),
                            410 => return Ok(Answer::Gone),
                            429 | 500..=599 => (MAX_RETRIES, self.asked_pause(&reply)),
                            403 => match reason(&reply).as_str() {
                                "rateLimitExceeded" | "userRateLimitExceeded" | "usageLimits" => {
                                    (MAX_RETRIES, self.asked_pause(&reply))
                                }
                                "quotaExceeded" | "dailyLimitExceeded" => return Err(CalendarError::Unavailable),
                                "insufficientPermissions" => return Err(CalendarError::ReconnectRequired),
                                _ => return Err(CalendarError::Failed),
                            },
                            _ => return Err(CalendarError::Failed),
                        },
                    }
                }
                Err(AuthError::Unavailable) => (MAX_OFFLINE_RETRIES, None),
                Err(AuthError::Transient) => (MAX_RETRIES, None),
                Err(AuthError::NotConnected | AuthError::Reconnect) => return Err(CalendarError::ReconnectRequired),
                Err(_) => return Err(CalendarError::Failed),
            };
            if !backoff.pause(&*self.wait, limit, after) {
                return Err(CalendarError::Unavailable);
            }
        }
    }

    fn asked_pause(&self, reply: &Reply) -> Option<std::time::Duration> {
        let value = reply.retry_after.as_deref()?;
        retry_after(&self.clock, value)
    }

    // Every page or none: what is returned is applied as a whole.
    fn pages(&self, path: &str, query: &[(&str, &str)]) -> Result<Result<(Vec<Value>, Value), Answer>, CalendarError> {
        let mut items = Vec::new();
        let mut token = String::new();
        for _ in 0..MAX_PAGES {
            let mut query = query.to_vec();
            if !token.is_empty() {
                query.push(("pageToken", &token));
            }
            let mut body = match self.get(path, &query)? {
                Answer::Body(body) => body,
                other => return Ok(Err(other)),
            };
            match body.get_mut("items").map(Value::take) {
                Some(Value::Array(found)) => items.extend(found),
                None => {}
                Some(_) => return Err(CalendarError::Failed),
            }
            match body["nextPageToken"].as_str() {
                Some(next) => token = next.to_owned(),
                None => return Ok(Ok((items, body))),
            }
        }
        Err(CalendarError::Failed)
    }
}

impl CalendarSource for GoogleCalendar {
    fn calendars(&self) -> Result<Vec<Calendar>, CalendarError> {
        let query = [("maxResults", "250"), ("fields", CALENDARS)];
        let Ok((items, _)) = self.pages("users/me/calendarList", &query)? else {
            return Err(CalendarError::Failed);
        };
        items
            .iter()
            .filter(|item| item["deleted"] != true)
            .map(|item| {
                let id = item["id"].as_str().ok_or(CalendarError::Failed)?;
                let name = item["summaryOverride"].as_str().or_else(|| item["summary"].as_str());
                Ok(Calendar {
                    id: id.to_owned(),
                    name: plain(name.unwrap_or_default()),
                })
            })
            .collect()
    }

    fn changes(&self, calendar: &str, window: Window, cursor: Option<&str>) -> Result<Delta, CalendarError> {
        let (from, until) = (instant(window.from), instant(window.until));
        let fields = format!("nextPageToken,nextSyncToken,items({EVENT})");
        let mut query = vec![
            ("singleEvents", "true"),
            ("timeZone", "UTC"),
            ("maxResults", "2500"),
            ("fields", fields.as_str()),
        ];
        // The API refuses a window together with a sync token.
        match cursor {
            Some(cursor) => query.push(("syncToken", cursor)),
            None => query.extend([("timeMin", from.as_str()), ("timeMax", until.as_str())]),
        }
        let path = format!("calendars/{}/events", percent(calendar));
        let (items, last) = match self.pages(&path, &query)? {
            Ok(read) => read,
            Err(Answer::Gone) if cursor.is_some() => return Err(CalendarError::CursorExpired),
            Err(_) => return Err(CalendarError::Failed),
        };
        let next = last["nextSyncToken"].as_str().ok_or(CalendarError::Failed)?;
        // A later page may carry a newer state of the same occurrence.
        let mut latest = BTreeMap::new();
        for item in &items {
            let id = item["id"].as_str().ok_or(CalendarError::Failed)?;
            latest.insert(id, occurrence(id, item)?);
        }
        let mut delta = Delta {
            cursor: Some(next.to_owned()),
            ..Delta::default()
        };
        for (id, found) in latest {
            match found {
                Some(found) => delta.changed.push(found),
                None => delta.removed.push(id.to_owned()),
            }
        }
        Ok(delta)
    }

    fn event(&self, calendar: &str, event: &str) -> Result<Option<Occurrence>, CalendarError> {
        let path = format!("calendars/{}/events/{}", percent(calendar), percent(event));
        match self.get(&path, &[("timeZone", "UTC"), ("fields", EVENT)])? {
            Answer::Body(item) => occurrence(event, &item),
            Answer::Missing | Answer::Gone => Ok(None),
        }
    }
}

fn body(reply: &Reply) -> Result<Value, CalendarError> {
    let parsed: Option<Value> = serde_json::from_slice(&reply.body).ok();
    parsed
        .filter(|body| body.is_object() && !reply.overflow)
        .ok_or(CalendarError::Failed)
}

fn reason(reply: &Reply) -> String {
    let body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    body["error"]["errors"][0]["reason"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

// `None` is an occurrence that was cancelled.
fn occurrence(id: &str, item: &Value) -> Result<Option<Occurrence>, CalendarError> {
    if item["status"] == "cancelled" {
        return Ok(None);
    }
    let (start, all_day) = moment(&item["start"])?;
    let (end, _) = moment(&item["end"])?;
    let title = plain(item["summary"].as_str().unwrap_or_default());
    Ok(Some(Occurrence {
        event: id.to_owned(),
        title: if title.is_empty() {
            "(sem título)".to_owned()
        } else {
            title
        },
        start,
        end,
        all_day,
    }))
}

// A whole day comes as a date, with no hour and no zone.
fn moment(value: &Value) -> Result<(OffsetDateTime, bool), CalendarError> {
    let parse = |text: &str| OffsetDateTime::parse(text, &Rfc3339).map_err(|_| CalendarError::Failed);
    if let Some(at) = value["dateTime"].as_str() {
        return Ok((parse(at)?, false));
    }
    let date = value["date"].as_str().ok_or(CalendarError::Failed)?;
    Ok((parse(&format!("{date}T00:00:00Z"))?, true))
}

// Titles are shown as text, on one line.
fn plain(text: &str) -> String {
    let spaced: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let words = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    words.chars().take(TITLE_CHARS).collect()
}

fn instant(at: OffsetDateTime) -> String {
    let at = at.to_offset(time::UtcOffset::UTC);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        at.year(),
        u8::from(at.month()),
        at.day(),
        at.hour(),
        at.minute(),
        at.second()
    )
}
