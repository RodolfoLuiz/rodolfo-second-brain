use std::io::Read;
use std::time::Duration;

use ureq::Agent;
use ureq::http::{Request, Response};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Body, Proxy};

pub(crate) const JSON_LIMIT: u64 = 8 << 20;

const CONNECT: Duration = Duration::from_secs(15);
const RESPONSE: Duration = Duration::from_secs(60);
const WHOLE: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Offline;

pub(crate) struct Reply {
    pub status: u16,
    pub location: Option<String>,
    pub range: Option<String>,
    pub retry_after: Option<String>,
    pub body: Vec<u8>,
    pub overflow: bool,
}

#[derive(Clone)]
pub(crate) struct Http {
    agent: Agent,
}

impl Http {
    pub fn new(secure: bool) -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .https_only(secure)
            .proxy(secure.then(Proxy::try_from_env).flatten())
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_connect(Some(CONNECT))
            .timeout_recv_response(Some(RESPONSE))
            .timeout_global(Some(WHOLE))
            .build();
        Self {
            agent: config.new_agent(),
        }
    }

    // Transport errors are reduced to one kind: their messages may carry addresses with capabilities.
    pub fn send(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
        limit: u64,
    ) -> Result<Reply, Offline> {
        let mut request = Request::builder().method(method).uri(url);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = match body {
            Some(body) => self.agent.run(request.body(body).map_err(|_| Offline)?),
            None => self.agent.run(request.body(()).map_err(|_| Offline)?),
        };
        reply(response.map_err(|_| Offline)?, limit)
    }
}

fn reply(response: Response<Body>, limit: u64) -> Result<Reply, Offline> {
    let header = |name: &str| {
        let value = response.headers().get(name)?;
        value.to_str().ok().map(str::to_owned)
    };
    let status = response.status().as_u16();
    let (location, range, retry_after) = (header("location"), header("range"), header("retry-after"));
    let mut body = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(limit.saturating_add(1))
        .read_to_end(&mut body)
        .map_err(|_| Offline)?;
    let overflow = body.len() as u64 > limit;
    body.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    Ok(Reply {
        status,
        location,
        range,
        retry_after,
        body,
        overflow,
    })
}
