use backup::{Payload, StoreError};
use serde_json::Value;

use super::api::{Api, Call, FIELDS, Fault, Remote, invalid, pause, proceed, success, unexpected};
use crate::Cancellation;
use crate::encode::form;
use crate::retry::Backoff;

pub(super) const MAX_SESSIONS: u32 = 3;

pub(super) enum Start {
    Session(String),
    FolderGone,
}

pub(super) fn initiate(api: &Api, metadata: &Value, total: u64, cancel: &Cancellation) -> Result<Start, StoreError> {
    let endpoints = api.auth.endpoints();
    let query = form(&[("uploadType", "resumable"), ("fields", FIELDS)]);
    let url = format!("{}?{query}", endpoints.upload);
    let body = metadata.to_string();
    let length = total.to_string();
    let call = Call {
        headers: &[
            ("Content-Type", "application/json; charset=UTF-8"),
            ("X-Upload-Content-Type", "application/octet-stream"),
            ("X-Upload-Content-Length", &length),
        ],
        body: Some(body.as_bytes()),
        ..Call::new("POST", &url)
    };
    let reply = api.call(&call, Some(cancel))?;
    match reply.status {
        200 => {}
        404 => return Ok(Start::FolderGone),
        status => return Err(unexpected(status)),
    }
    let location = reply.location.ok_or_else(invalid)?;
    // The session receives the data and the token, so it must be on the same host.
    if !location.starts_with(&endpoints.upload_origin) {
        return Err(StoreError::Failed("endereço de envio inesperado".to_owned()));
    }
    Ok(Start::Session(location))
}

pub(super) struct Upload<'a> {
    pub api: &'a Api,
    pub payload: &'a dyn Payload,
    pub chunk: usize,
    pub cancel: &'a Cancellation,
}

pub(super) enum Sent {
    Done(Box<Remote>),
    Expired,
}

impl Upload<'_> {
    pub fn drive(
        &self,
        session: &str,
        resumed: bool,
        keep_alive: &dyn Fn() -> Result<(), StoreError>,
    ) -> Result<Sent, StoreError> {
        let total = self.payload.size();
        let mut buffer = vec![0; self.chunk];
        let mut offset = 0;
        let mut ask = resumed;
        let mut renewed = false;
        let mut backoff = Backoff::default();
        loop {
            proceed(Some(self.cancel))?;
            keep_alive()?;
            let count = if ask { 0 } else { self.fill(&mut buffer, offset)? };
            let range = if ask {
                Some(format!("bytes */{total}"))
            } else {
                (count > 0).then(|| format!("bytes {offset}-{}/{total}", offset + count as u64 - 1))
            };
            let headers: Vec<(&str, &str)> = range.iter().map(|range| ("Content-Range", range.as_str())).collect();
            let call = Call {
                headers: &headers,
                body: Some(&buffer[..count]),
                ..Call::new("PUT", session)
            };
            match self.api.once(&call) {
                Ok(reply) => match reply.status {
                    200 | 201 => {
                        let remote = Remote::parse(&success(&reply)?).ok_or_else(invalid)?;
                        return Ok(Sent::Done(Box::new(remote)));
                    }
                    308 => {
                        let accepted = accepted(reply.range.as_deref())?.min(total);
                        if accepted > offset {
                            backoff.reset();
                            renewed = false;
                        } else if !ask {
                            pause(&mut backoff, &*self.api.wait, StoreError::Transient, None)?;
                        }
                        offset = accepted;
                        ask = total > 0 && offset >= total;
                        if ask {
                            pause(&mut backoff, &*self.api.wait, StoreError::Transient, None)?;
                        }
                    }
                    404 | 410 => return Ok(Sent::Expired),
                    status => return Err(unexpected(status)),
                },
                Err(Fault::Retry { error, after }) => {
                    pause(&mut backoff, &*self.api.wait, error, after)?;
                    ask = true;
                }
                Err(Fault::Unauthorized) if !renewed => {
                    renewed = true;
                    ask = true;
                }
                Err(Fault::Unauthorized) => return Err(StoreError::Disconnected),
                Err(Fault::Fatal(error)) => return Err(error),
            }
        }
    }

    fn fill(&self, buffer: &mut [u8], offset: u64) -> Result<usize, StoreError> {
        let left = self.payload.size().saturating_sub(offset);
        let wanted = usize::try_from(left).unwrap_or(buffer.len()).min(buffer.len());
        let mut filled = 0;
        while filled < wanted {
            let count = self
                .payload
                .read_at(offset + filled as u64, &mut buffer[filled..wanted])
                .map_err(|error| StoreError::Failed(error.0))?;
            if count == 0 {
                return Err(StoreError::Failed("conteúdo menor que o informado".to_owned()));
            }
            filled += count;
        }
        Ok(filled)
    }
}

fn accepted(range: Option<&str>) -> Result<u64, StoreError> {
    let Some(range) = range else {
        return Ok(0);
    };
    let last = range.strip_prefix("bytes=0-").and_then(|last| last.parse::<u64>().ok());
    last.map(|last| last.saturating_add(1)).ok_or_else(invalid)
}
