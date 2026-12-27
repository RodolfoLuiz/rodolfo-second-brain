use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::harness::{App, Home, serial, wait_for};

// The first file of the pinned model has this size; zeros of that length never match its digest.
const GRAPH_BYTES: usize = 724_923;

struct Hub {
    url: String,
    asked: Arc<Mutex<Vec<String>>>,
}

// A trickling hub hands out the bytes slowly enough for the download to be cancelled.
fn hub(trickle: bool) -> Hub {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut lines = BufReader::new(stream.try_clone().expect("clone")).lines();
            let request = lines.next().and_then(Result::ok).unwrap_or_default();
            lines.map_while(Result::ok).take_while(|line| !line.is_empty()).count();
            seen.lock().expect("asked").push(request);
            let head = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {GRAPH_BYTES}\r\nContent-Range: bytes 0-{}/{GRAPH_BYTES}\r\nConnection: close\r\n\r\n",
                GRAPH_BYTES - 1
            );
            let _ = stream.write_all(head.as_bytes());
            let piece = if trickle { 4096 } else { GRAPH_BYTES };
            for bytes in vec![0u8; GRAPH_BYTES].chunks(piece) {
                if stream.write_all(bytes).is_err() {
                    break;
                }
                if trickle {
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        }
    });
    Hub { url, asked }
}

fn settings(home: &Home, origin: Option<&str>) -> App {
    let mut command = home.command();
    if let Some(origin) = origin {
        command.env("BRAIN_TEST_MODEL_ORIGIN", origin);
    }
    let mut app = App::spawn(home, command);
    app.wait("document.activeElement?.tagName === 'INPUT'");
    app.control('5');
    app.wait_text("#model-state", "Indisponível");
    app
}

fn confirm(app: &mut App, offer: &str) {
    app.tab_to(offer);
    app.enter();
    app.wait("document.activeElement?.innerText === 'Não baixar'");
    app.tab_to("Baixar agora");
    app.enter();
}

#[test]
fn download_corrompido() {
    let _serial = serial();
    let home = Home::new();
    let hub = hub(false);
    let mut app = settings(&home, Some(&hub.url));

    app.tab_to("Baixar modelo…");
    app.enter();
    for shown in ["2,12 GB", "/BAAI/bge-m3 (revisão 5617a9f6)", "MIT"] {
        app.wait_text("#model-confirm", shown);
    }
    app.screenshot("modelo-confirmacao");
    app.wait("document.activeElement?.innerText === 'Não baixar'");
    app.enter();
    app.wait("document.getElementById('model-confirm') === null");
    assert!(
        hub.asked.lock().expect("asked").is_empty(),
        "nothing before the confirmation"
    );

    confirm(&mut app, "Baixar modelo…");

    app.wait_text("#model-problem", "não passou na verificação e foi descartado");
    app.wait_text("#model-offer", "Tentar de novo…");
    app.wait_text("#model-state", "Indisponível");
    let folder = home.path().join("models").join("BAAI--bge-m3-5617a9f6").join("onnx");
    assert!(!folder.join("model.onnx").exists() && !folder.join("model.onnx.part").exists());

    confirm(&mut app, "Tentar de novo…");
    wait_for("the retry", || {
        (hub.asked.lock().expect("asked").len() == 2).then_some(())
    });
    app.wait_text("#model-problem", "não passou na verificação");
    app.close();
}

#[test]
fn o_download_do_modelo_pode_ser_cancelado_e_sem_rede_avisa() {
    let _serial = serial();
    let home = Home::new();
    let mut app = settings(&home, None);
    confirm(&mut app, "Baixar modelo…");
    app.wait_text("#model-problem", "Sem conexão");
    app.close();

    let hub = hub(true);
    let mut app = settings(&home, Some(&hub.url));
    confirm(&mut app, "Baixar modelo…");
    app.wait_text("#model-progress", "de 2,12 GB");
    app.tab_to("Cancelar download");
    app.enter();
    app.wait_text("#model-problem", "Download cancelado");
    app.wait_text("#model-state", "Indisponível");
    app.close();
}

// Files of the pinned sizes and the marker are what an installed model looks like to the screen.
fn pretend_installed(home: &Home) -> std::path::PathBuf {
    let folder = home.path().join("models").join("BAAI--bge-m3-5617a9f6");
    std::fs::create_dir_all(folder.join("onnx")).expect("folder");
    for (file, size) in [
        ("onnx/model.onnx", 724_923),
        ("onnx/model.onnx_data", 2_266_820_608),
        ("onnx/Constant_7_attr__value", 65_552),
        ("tokenizer.json", 17_098_108),
        ("config.json", 687),
        ("special_tokens_map.json", 964),
        ("tokenizer_config.json", 444),
    ] {
        let created = std::fs::File::create(folder.join(file)).expect(file);
        created.set_len(size).expect("size");
    }
    std::fs::write(folder.join("verified"), "5617a9f61b028005a4858fdac845db406aefb181").expect("marker");
    folder
}

#[test]
fn remover_o_modelo_pede_confirmacao() {
    let _serial = serial();
    let home = Home::new();
    let folder = pretend_installed(&home);
    let mut app = App::ready(&home);
    app.control('5');
    app.wait_text("#model-state", "está instalado");

    app.tab_to("Remover o modelo do computador");
    app.enter();
    app.wait_text("#model-removal", "baixar 2,12 GB de novo");
    app.wait("document.activeElement?.innerText === 'Manter o modelo'");
    app.enter();
    app.wait("document.getElementById('model-removal') === null");
    assert!(folder.join("verified").exists());

    app.tab_to("Remover o modelo do computador");
    app.enter();
    app.wait("document.activeElement?.innerText === 'Manter o modelo'");
    app.tab_to("Remover");
    app.enter();
    app.wait_text("#model-state", "Indisponível");
    assert!(!folder.exists());
    app.close();
}
