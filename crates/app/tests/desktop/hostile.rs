use std::io::Read;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use serde_json::json;

use crate::archive::{deflated, stored};
use crate::books::{opening_with, page, png};
use crate::harness::{App, Home, serial, wait_for};
use crate::reading::{import, in_book, launch, open_book, passage, study_library, wait_on_screen};

const TITLE: &str = "Livro Hostil";
const TEXT: &str = "Este texto precisa continuar legível.";
const ADDRESS: &str = "https://example.org/fora?origem=livro";

#[derive(Default)]
struct Seen {
    connections: AtomicUsize,
    requests: AtomicUsize,
}

// Any TCP connection counts, whether or not a request follows.
fn listen() -> (String, Arc<Seen>) {
    let listener = TcpListener::bind(("127.0.0.2", 0)).expect("listener");
    let base = format!("http://{}", listener.local_addr().expect("address"));
    let seen = Arc::new(Seen::default());
    let counter = Arc::clone(&seen);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            counter.connections.fetch_add(1, Ordering::SeqCst);
            let counter = Arc::clone(&counter);
            thread::spawn(move || {
                let mut stream = stream;
                stream.set_read_timeout(Some(Duration::from_secs(3))).ok();
                let mut first = [0; 4];
                if stream.read(&mut first).is_ok_and(|read| read > 0) {
                    counter.requests.fetch_add(1, Ordering::SeqCst);
                }
            });
        }
    });
    (base, seen)
}

// A meta refresh replaces the whole page, so it only goes in when something is there to stop it.
fn hostile(base: &str, refresh: bool) -> Vec<u8> {
    let mark = "document.documentElement.setAttribute('data-ran-";
    let spoof = "{type:'mark',bookId:'x',style:'yellow',note:false,anchor:{cfi:'epubcfi(/6/2)',quote:'forjado',before:'',after:'',chapter:''}}";
    let body = format!(
        "<p>{TEXT}</p>\
         <p><a id=\"out\" href=\"{ADDRESS}\">um endereço de fora</a></p>\
         <p><a id=\"js\" href=\"javascript:{mark}href','1')\">um link com código</a></p>\
         <script>{mark}script','1'); fetch('{base}/fetch'); new Image().src='{base}/script-image';\
         try {{ window.parent.parent.postMessage({spoof}, '*'); window.parent.postMessage({spoof}, '*'); }} catch (e) {{}}</script>\
         <script src=\"{base}/remoto.js\"></script>\
         <script src=\"evil.js\"></script>\
         <img src=\"{base}/img.png\" alt=\"\"/>\
         <img src=\"figura.png\" alt=\"\" onload=\"{mark}onload','1')\"/>\
         <img src=\"nao-existe.png\" alt=\"\" onerror=\"{mark}onerror','1')\"/>\
         <svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"20\" height=\"20\" onload=\"{mark}svgload','1')\">\
         <script>{mark}svgscript','1')</script><image xlink:href=\"{base}/svg.png\" width=\"10\" height=\"10\"/></svg>\
         <iframe src=\"{base}/frame\"></iframe>\
         <iframe srcdoc=\"&lt;img src='{base}/srcdoc'&gt;\"></iframe>\
         <object data=\"{base}/object\"></object><embed src=\"{base}/embed\"/>\
         <video src=\"{base}/video\" poster=\"{base}/poster\" autoplay=\"autoplay\"></video>\
         <audio src=\"{base}/audio\" autoplay=\"autoplay\"></audio>\
         <form action=\"{base}/form\" method=\"get\"><button type=\"submit\">enviar</button></form>\
         <img srcset=\"{base}/srcset 1x\" alt=\"\"/>\
         <div style=\"background-image:url({base}/inline-style); width:10px; height:10px\">.</div>\
         <p class=\"fonte remota\">fonte</p>"
    );
    let refresh = if refresh {
        format!("<meta http-equiv=\"refresh\" content=\"0;url={base}/refresh\"/>")
    } else {
        String::new()
    };
    let head = format!(
        "{refresh}\
         <link rel=\"stylesheet\" href=\"{base}/remoto.css\"/>\
         <link rel=\"stylesheet\" href=\"livro.css\"/>\
         <link rel=\"preconnect\" href=\"{base}\"/><link rel=\"prefetch\" href=\"{base}/prefetch\"/>\
         <link rel=\"preload\" as=\"image\" href=\"{base}/preload\"/>\
         <base href=\"{base}/base/\"/>"
    );
    let css = format!(
        "@import url('{base}/import.css'); .remota {{ background: url({base}/css-background); }}\n\
         @font-face {{ font-family: fora; src: url({base}/fonte.woff2); }} .fonte {{ font-family: fora; }}"
    );
    let chapter = page("Hostil", &body).replace("</head>", &format!("{head}</head>"));
    let extra = vec![
        (stored("OEBPS/figura.png", &png(8, 8, [1, 2, 3])), "image/png"),
        (deflated("OEBPS/livro.css", css.as_bytes()), "text/css"),
        (
            deflated("OEBPS/evil.js", format!("{mark}packaged','1')").as_bytes()),
            "text/javascript",
        ),
        (
            deflated("OEBPS/armadilha.xhtml", chapter.as_bytes()),
            "application/xhtml+xml",
        ),
    ];
    opening_with(TITLE, "Ninguém", extra, "armadilha.xhtml")
}

struct Outcome {
    ran: Vec<String>,
    connections: usize,
    requests: usize,
}

fn read_hostile(off: &str) -> Outcome {
    let home = Home::new();
    let (base, seen) = listen();
    let refresh = !(off.contains("sandbox") && off.contains("sanitize"));
    let mut app = launch(&home, &[("hostil.epub", &hostile(&base, refresh))], off);
    study_library(&mut app, "ML");
    import(&mut app);
    open_book(&mut app, TITLE);
    wait_on_screen(&app, TEXT);
    click_in_book(&mut app, "um link com código");
    // Nothing announces that a connection will not happen, so the page gets time to try.
    thread::sleep(Duration::from_secs(3));
    let ran = in_book(
        &app,
        "d.documentElement.getAttributeNames().filter(n => n.startsWith('data-ran-'))",
    )
    .expect("the text of the book is shown");
    let ran = serde_json::from_value(ran).expect("names");
    assert_eq!(
        in_book(&app, &format!("d.body.innerText.includes({})", json!(TEXT))),
        Some(json!(true))
    );
    app.screenshot("42-livro-hostil");
    assert_eq!(crate::reading::count(&home, "SELECT count(*) FROM annotation"), 0);
    app.close();
    Outcome {
        ran,
        connections: seen.connections.load(Ordering::SeqCst),
        requests: seen.requests.load(Ordering::SeqCst),
    }
}

fn click_in_book(app: &mut App, text: &str) {
    wait_on_screen(app, text);
    let line = passage(app, text)[0];
    let frame = app
        .page
        .eval("(r => [r.x, r.y])(document.getElementById('reader-frame').getBoundingClientRect())");
    let x = frame[0].as_f64().expect("x") + line.x + line.width / 2.0;
    let y = frame[1].as_f64().expect("y") + line.y + line.height / 2.0;
    app.click(x, y);
}

fn assert_quiet(outcome: &Outcome, layer: &str) {
    assert!(outcome.ran.is_empty(), "{layer}: scripts ran: {:?}", outcome.ran);
    assert_eq!(outcome.connections, 0, "{layer}: the book reached the network");
}

#[test]
fn livro_com_script() {
    let _serial = serial();
    let control = read_hostile("csp,sandbox,sanitize,hosts");
    assert!(
        control.ran.iter().any(|name| name == "data-ran-script"),
        "the control proves nothing: {:?}",
        control.ran
    );
    assert!(control.connections > 0, "the counter saw nothing with every layer off");
    assert_quiet(&read_hostile(""), "all layers");
}

#[test]
fn o_saneamento_sozinho_segura_o_livro_hostil() {
    let _serial = serial();
    assert_quiet(&read_hostile("csp,sandbox,hosts"), "sanitizing");
}

#[test]
fn a_regra_de_host_sozinha_segura_a_rede() {
    let _serial = serial();
    assert_eq!(read_hostile("csp,sandbox,sanitize").connections, 0);
}

#[test]
fn a_csp_sozinha_segura_scripts_e_pedidos() {
    let _serial = serial();
    let outcome = read_hostile("sandbox,sanitize,hosts");
    assert!(outcome.ran.is_empty(), "scripts ran: {:?}", outcome.ran);
    assert_eq!(outcome.requests, 0, "the book asked the server for something");
}

#[test]
fn o_sandbox_sozinho_segura_os_scripts() {
    let _serial = serial();
    let outcome = read_hostile("csp,sanitize,hosts");
    assert!(outcome.ran.is_empty(), "scripts ran: {:?}", outcome.ran);
}

#[test]
fn link_externo_so_abre_depois_de_confirmar() {
    let _serial = serial();
    let home = Home::new();
    let (base, seen) = listen();
    let mut app = launch(&home, &[("hostil.epub", &hostile(&base, true))], "");
    study_library(&mut app, "ML");
    import(&mut app);
    open_book(&mut app, TITLE);
    assert_eq!(
        app.page.eval("document.getElementById('external') === null"),
        json!(true)
    );
    click_in_book(&mut app, "um endereço de fora");
    app.wait_text("#external", ADDRESS);
    app.screenshot("43-link-externo");
    app.wait("document.activeElement?.innerText === 'Cancelar'");
    app.enter();
    app.wait("document.getElementById('external') === null");
    wait_for("the book again", || {
        (in_book(&app, "d.body !== null") == Some(json!(true))).then_some(())
    });
    assert_eq!(seen.connections.load(Ordering::SeqCst), 0);
    app.close();
}
