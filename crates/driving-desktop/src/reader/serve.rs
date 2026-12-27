use std::str::FromStr;

use kernel::{Sha256, SpaceId};
use reading::Reading;

pub const SCHEME: &str = "livro";
pub const ORIGIN: &str = "http://livro.localhost";
pub const PAGE: &str = "http://livro.localhost/leitor.html";

const READER_JS: &[u8] = include_bytes!("../../../../web/dist/reader.js");
const READER_CSS: &[u8] = include_bytes!("../../../../web/dist/reader.css");

const POLICY: &str = "default-src 'none'; script-src http://livro.localhost/leitor.js; \
                      style-src 'self' blob: 'unsafe-inline'; img-src blob: data:; font-src blob: data:; \
                      media-src blob: data:; connect-src http://livro.localhost/livro/; frame-src blob:; \
                      object-src 'none'; base-uri 'none'; form-action 'none'";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guards {
    pub csp: bool,
    pub sandbox: bool,
    pub sanitize: bool,
    pub hosts: bool,
}

impl Default for Guards {
    fn default() -> Self {
        Self {
            csp: true,
            sandbox: true,
            sanitize: true,
            hosts: true,
        }
    }
}

// Each layer is switched off only to prove the others in tests.
pub fn guards(off: Option<&str>, debug_build: bool) -> Guards {
    let off = off.filter(|_| debug_build).unwrap_or_default();
    let on = |layer| !off.split(',').any(|one| one == layer);
    Guards {
        csp: on("csp"),
        sandbox: on("sandbox"),
        sanitize: on("sanitize"),
        hosts: on("hosts"),
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Access {
    pub library: Option<SpaceId>,
    pub book: Option<Sha256>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Served {
    pub status: u16,
    pub content_type: &'static str,
    pub csp: Option<String>,
    pub body: Vec<u8>,
}

pub fn serve(path: &str, guards: Guards, host_origin: &str, access: Access, reading: &Reading<'_>) -> Served {
    let found = match path {
        "/leitor.html" => Some(("text/html; charset=utf-8", page(guards, host_origin).into_bytes())),
        "/leitor.js" => Some(("text/javascript; charset=utf-8", READER_JS.to_vec())),
        "/leitor.css" => Some(("text/css; charset=utf-8", READER_CSS.to_vec())),
        _ => stored(path, access, reading),
    };
    let csp = guards.csp.then(|| format!("{POLICY}; frame-ancestors {host_origin}"));
    match found {
        Some((content_type, body)) => Served {
            status: 200,
            content_type,
            csp,
            body,
        },
        None => Served {
            status: 404,
            content_type: "text/plain",
            csp,
            body: Vec::new(),
        },
    }
}

fn stored(path: &str, access: Access, reading: &Reading<'_>) -> Option<(&'static str, Vec<u8>)> {
    let space = access.library?;
    if let Some(hash) = path.strip_prefix("/livro/") {
        let hash = Sha256::from_str(hash).ok().filter(|hash| access.book == Some(*hash))?;
        let content = reading.content(space, hash).ok()?;
        return Some(("application/epub+zip", content));
    }
    let hash = Sha256::from_str(path.strip_prefix("/capa/")?).ok()?;
    let cover = reading.cover(space, hash).ok()??;
    Some((cover.kind.media_type(), cover.bytes))
}

fn page(guards: Guards, host_origin: &str) -> String {
    let context_menu = if cfg!(debug_assertions) { "on" } else { "off" };
    let off: Vec<&str> = [("sandbox", guards.sandbox), ("sanitize", guards.sanitize)]
        .into_iter()
        .filter_map(|(layer, on)| (!on).then_some(layer))
        .collect();
    let off = off.join(",");
    format!(
        "<!doctype html><html lang=\"pt-BR\"><head><meta charset=\"utf-8\"><title>Leitor</title>\
         <link rel=\"stylesheet\" href=\"/leitor.css\"></head>\
         <body data-host-origin=\"{host_origin}\" data-off=\"{off}\" data-context-menu=\"{context_menu}\">\
         <script src=\"/leitor.js\"></script></body></html>"
    )
}
