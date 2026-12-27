use std::str::FromStr;

use kernel::{NoteId, Sha256, SpaceId};
use notes::ImageType;

pub const SCHEME: &str = "editor";
pub const ORIGIN: &str = "http://editor.localhost";
pub const PAGE: &str = "http://editor.localhost/frame.html";

const EDITOR_JS: &[u8] = include_bytes!("../../../web/dist/editor.js");
const EDITOR_CSS: &[u8] = include_bytes!("../../../web/dist/editor.css");
const FRAME_CSS: &[u8] = include_bytes!("../assets/frame.css");
const BOOT_JS: &[u8] = b"BrainEditor.startFrame(window);\n";

// What the frame is showing decides whose images it may read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Note(NoteId),
    Card(SpaceId),
    Draft(SpaceId),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Served {
    pub status: u16,
    pub content_type: &'static str,
    pub csp: String,
    pub body: Vec<u8>,
}

pub fn policy(nonce: &str, host_origin: &str) -> String {
    format!(
        "default-src 'none'; script-src 'self'; style-src 'self' 'nonce-{nonce}'; style-src-attr 'unsafe-inline'; \
         img-src 'self' data:; font-src data:; connect-src 'none'; frame-src 'none'; object-src 'none'; \
         base-uri 'none'; form-action 'none'; frame-ancestors {host_origin}"
    )
}

pub fn serve(
    path: &str,
    nonce: &str,
    host_origin: &str,
    image: impl FnOnce(Sha256) -> Option<(ImageType, Vec<u8>)>,
) -> Served {
    let found = match path {
        "/frame.html" => Some(("text/html; charset=utf-8", page(nonce, host_origin).into_bytes())),
        "/frame.css" => Some(("text/css; charset=utf-8", FRAME_CSS.to_vec())),
        "/editor.css" => Some(("text/css; charset=utf-8", EDITOR_CSS.to_vec())),
        "/editor.js" => Some(("text/javascript; charset=utf-8", EDITOR_JS.to_vec())),
        "/boot.js" => Some(("text/javascript; charset=utf-8", BOOT_JS.to_vec())),
        _ => path
            .strip_prefix("/anexo/")
            .and_then(|hash| Sha256::from_str(hash).ok())
            .and_then(image)
            .map(|(kind, bytes)| (kind.media_type(), bytes)),
    };
    let csp = policy(nonce, host_origin);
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

fn page(nonce: &str, host_origin: &str) -> String {
    let context_menu = if cfg!(debug_assertions) { "on" } else { "off" };
    format!(
        "<!doctype html><html lang=\"pt-BR\"><head><meta charset=\"utf-8\"><title>Editor</title>\
         <link rel=\"stylesheet\" href=\"/editor.css\"><link rel=\"stylesheet\" href=\"/frame.css\"></head>\
         <body data-host-origin=\"{host_origin}\" data-nonce=\"{nonce}\" \
         data-context-menu=\"{context_menu}\"><div id=\"editor\"></div>\
         <script src=\"/editor.js\"></script><script src=\"/boot.js\"></script></body></html>"
    )
}
