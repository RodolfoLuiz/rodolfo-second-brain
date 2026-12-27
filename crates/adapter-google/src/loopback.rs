use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use kernel::Secret;

use crate::encode::decode;
use crate::{AuthError, Cancellation};

const PATH: &str = "/oauth/callback";
const POLL: Duration = Duration::from_millis(20);
const READ: Duration = Duration::from_secs(2);
const MAX_HEAD: usize = 8 * 1024;

const DONE: &str = "Autorização concluída. Pode fechar esta janela e voltar ao app.";
const REFUSED: &str = "A autorização não foi concluída. Volte ao app para tentar de novo.";
const UNEXPECTED: &str = "Requisição não reconhecida.";

pub(crate) struct Loopback {
    listener: TcpListener,
    host: String,
}

impl Loopback {
    pub fn bind() -> Result<Self, AuthError> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|_| AuthError::Listener)?;
        listener.set_nonblocking(true).map_err(|_| AuthError::Listener)?;
        let port = listener.local_addr().map_err(|_| AuthError::Listener)?.port();
        Ok(Self {
            listener,
            host: format!("127.0.0.1:{port}"),
        })
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://{}{PATH}", self.host)
    }

    pub fn wait(self, state: &str, cancel: &Cancellation, timeout: Duration) -> Result<Secret, AuthError> {
        let deadline = Instant::now() + timeout;
        loop {
            if cancel.is_cancelled() {
                return Err(AuthError::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(AuthError::TimedOut);
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(outcome) = self.answer(stream, state) {
                        return outcome;
                    }
                }
                Err(_) => thread::sleep(POLL),
            }
        }
    }

    fn answer(&self, mut stream: TcpStream, state: &str) -> Option<Result<Secret, AuthError>> {
        stream.set_nonblocking(false).ok()?;
        stream.set_read_timeout(Some(READ)).ok()?;
        stream.set_write_timeout(Some(READ)).ok()?;
        let head = read_head(&mut stream)?;
        let mut lines = head.split("\r\n");
        let mut request = lines.next()?.split(' ');
        let (method, target) = (request.next()?, request.next()?);
        let host = lines.find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("host").then(|| value.trim())
        });
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        if method != "GET" || path != PATH || host != Some(self.host.as_str()) {
            respond(stream, "404 Not Found", UNEXPECTED);
            return None;
        }
        let parameter = |key: &str| {
            let found = query
                .split('&')
                .filter_map(|pair| pair.split_once('='))
                .find(|(name, _)| *name == key);
            found.map(|(_, value)| decode(value))
        };
        let outcome = match (parameter("error"), parameter("code")) {
            _ if parameter("state").as_deref() != Some(state) => None,
            (Some(_), _) => Some(Err(AuthError::Denied)),
            (None, Some(code)) => Some(Ok(Secret::new(code))),
            (None, None) => None,
        };
        match &outcome {
            Some(Ok(_)) => respond(stream, "200 OK", DONE),
            Some(Err(_)) => respond(stream, "200 OK", REFUSED),
            None => respond(stream, "400 Bad Request", UNEXPECTED),
        }
        outcome
    }
}

fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    let mut buffer = [0; 1024];
    let deadline = Instant::now() + READ;
    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
        let count = stream.read(&mut buffer).ok()?;
        if count == 0 || head.len() + count > MAX_HEAD || Instant::now() > deadline {
            return None;
        }
        head.extend_from_slice(&buffer[..count]);
    }
    String::from_utf8(head).ok()
}

fn respond(mut stream: TcpStream, status: &str, message: &str) {
    let page = format!("<!doctype html><meta charset=\"utf-8\"><title>Google</title><p>{message}</p>");
    let answer = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'\r\n\
         Connection: close\r\n\r\n{page}",
        page.len()
    );
    let _ = stream.write_all(answer.as_bytes());
    let _ = stream.shutdown(Shutdown::Write);
}
