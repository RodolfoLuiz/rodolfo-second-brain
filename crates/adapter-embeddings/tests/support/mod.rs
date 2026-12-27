#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use adapter_embeddings::{Digest, ModelFile, ModelSpec};
use sha1::Sha1;
use sha2::{Digest as _, Sha256};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn file(path: &str, content: &[u8]) -> ModelFile {
    ModelFile {
        path: path.to_owned(),
        size: content.len() as u64,
        digest: Digest::Sha256(hex(&Sha256::digest(content))),
    }
}

pub fn git_file(path: &str, content: &[u8]) -> ModelFile {
    let mut blob = <Sha1 as sha1::Digest>::new();
    sha1::Digest::update(&mut blob, format!("blob {}\0", content.len()));
    sha1::Digest::update(&mut blob, content);
    ModelFile {
        path: path.to_owned(),
        size: content.len() as u64,
        digest: Digest::GitBlob(hex(&sha1::Digest::finalize(blob))),
    }
}

pub type Files = Vec<(String, Vec<u8>)>;

pub fn spec(files: &Files, dimensions: usize) -> ModelSpec {
    let content = |name: &str| &files.iter().find(|(path, _)| path == name).expect(name).1;
    ModelSpec {
        name: "tiny@1".to_owned(),
        dimensions,
        repository: "test/tiny".to_owned(),
        revision: "abc123".to_owned(),
        license: "MIT".to_owned(),
        max_tokens: 64,
        graph: file("onnx/model.onnx", content("onnx/model.onnx")),
        weights: vec![file("onnx/model.onnx_data", content("onnx/model.onnx_data"))],
        tokenizer: file("tokenizer.json", content("tokenizer.json")),
        config: git_file("config.json", content("config.json")),
        special_tokens: git_file("special_tokens_map.json", content("special_tokens_map.json")),
        tokenizer_config: git_file("tokenizer_config.json", content("tokenizer_config.json")),
    }
}

#[derive(Default)]
pub struct Faults {
    pub cut_after: Option<usize>,
    // Sends this many bytes and then nothing, keeping the connection open.
    pub stall_after: Option<usize>,
    // Sends in this many pieces, with a pause before each.
    pub trickle: Option<(usize, std::time::Duration)>,
    pub ignore_range: bool,
    pub status: Option<u16>,
}

// The path asked for and its `Range`.
pub type Asked = (String, Option<String>);

pub struct Hub {
    pub url: String,
    pub faults: Arc<Mutex<Faults>>,
    pub requests: Arc<Mutex<Vec<Asked>>>,
}

// Serves the files of one repository; a fault applies to every request until it is cleared.
pub fn hub(files: Files) -> Hub {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let faults = Arc::new(Mutex::new(Faults::default()));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let (shared, seen) = (Arc::clone(&faults), Arc::clone(&requests));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut lines = BufReader::new(stream.try_clone().expect("clone")).lines();
            let request = lines.next().and_then(Result::ok).unwrap_or_default();
            let mut range = None;
            for line in lines.map_while(Result::ok).take_while(|line| !line.is_empty()) {
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("range")
                {
                    range = Some(value.trim().to_owned());
                }
            }
            let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
            seen.lock().expect("requests").push((path.clone(), range.clone()));
            let faults = shared.lock().expect("faults");
            let name = path.strip_prefix("/test/tiny/resolve/abc123/");
            let body = name.and_then(|name| files.iter().find(|(known, _)| known == name));
            let Some((_, body)) = body.filter(|_| faults.status.is_none()) else {
                let status = faults.status.unwrap_or(404);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                continue;
            };
            let asked = range.as_deref().filter(|_| !faults.ignore_range);
            let span = asked.and_then(|range| range.strip_prefix("bytes=")?.split_once('-'));
            let (status, from, to) = match span {
                Some((from, to)) => {
                    let to = to
                        .parse::<usize>()
                        .map_or(body.len(), |last| (last + 1).min(body.len()));
                    (206, from.parse::<usize>().expect("range"), to)
                }
                None => (200, 0, body.len()),
            };
            let part = &body[from..to];
            let _ = write!(
                stream,
                "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{}\r\nConnection: close\r\n\r\n",
                part.len(),
                to.saturating_sub(1),
                body.len()
            );
            if let Some(limit) = faults.stall_after {
                let _ = stream.write_all(&part[..limit.min(part.len())]);
                drop(faults);
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(8));
                    drop(stream);
                });
                continue;
            }
            let sent = faults.cut_after.map_or(part.len(), |limit| limit.min(part.len()));
            match faults.trickle {
                Some((pieces, pause)) => {
                    for piece in part[..sent].chunks(part.len().div_ceil(pieces).max(1)) {
                        std::thread::sleep(pause);
                        if stream.write_all(piece).is_err() {
                            break;
                        }
                    }
                }
                None => {
                    let _ = stream.write_all(&part[..sent]);
                }
            }
        }
    });
    Hub { url, faults, requests }
}

// A hand-written ONNX protobuf: hidden[b, s, 2] = [token id, constant kept in model.onnx_data].
pub mod onnx {
    fn varint(mut value: u64) -> Vec<u8> {
        let mut out = Vec::new();
        while value >= 0x80 {
            out.push((value as u8 & 0x7f) | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
        out
    }

    fn number(field: u64, value: u64) -> Vec<u8> {
        [varint(field << 3), varint(value)].concat()
    }

    fn bytes(field: u64, value: &[u8]) -> Vec<u8> {
        [varint((field << 3) | 2), varint(value.len() as u64), value.to_vec()].concat()
    }

    const FLOAT: u64 = 1;
    const INT64: u64 = 7;

    fn value(name: &str, element: u64, dims: &[&str]) -> Vec<u8> {
        let shape: Vec<u8> = dims
            .iter()
            .flat_map(|dim| {
                let dim = match dim.parse::<u64>() {
                    Ok(size) => number(1, size),
                    Err(_) => bytes(2, dim.as_bytes()),
                };
                bytes(1, &dim)
            })
            .collect();
        let tensor = [number(1, element), bytes(2, &shape)].concat();
        [bytes(1, name.as_bytes()), bytes(2, &bytes(1, &tensor))].concat()
    }

    fn node(operator: &str, inputs: &[&str], output: &str, attribute: Option<(&str, u64)>) -> Vec<u8> {
        let mut out: Vec<u8> = inputs.iter().flat_map(|input| bytes(1, input.as_bytes())).collect();
        out.extend(bytes(2, output.as_bytes()));
        out.extend(bytes(4, operator.as_bytes()));
        if let Some((name, value)) = attribute {
            let attribute = [bytes(1, name.as_bytes()), number(3, value), number(20, 2)].concat();
            out.extend(bytes(5, &attribute));
        }
        bytes(1, &out)
    }

    pub fn model() -> (Vec<u8>, Vec<u8>) {
        let weights = 4.0f32.to_le_bytes().to_vec();
        let location = [bytes(1, b"location"), bytes(2, b"model.onnx_data")].concat();
        let constant = [
            number(1, 1),
            number(2, FLOAT),
            bytes(8, b"constant"),
            bytes(13, &location),
            number(14, 1),
        ]
        .concat();
        let axes = [number(1, 1), number(2, INT64), bytes(7, &varint(2)), bytes(8, b"axes")].concat();
        let graph = [
            node("Cast", &["input_ids"], "ids", Some(("to", FLOAT))),
            node("Unsqueeze", &["ids", "axes"], "first", None),
            node("Mul", &["first", "zero"], "nothing", None),
            node("Add", &["nothing", "constant"], "second", None),
            node("Concat", &["first", "second"], "last_hidden_state", Some(("axis", 2))),
            bytes(2, b"tiny"),
            bytes(5, &constant),
            bytes(5, &axes),
            bytes(
                5,
                &[number(2, FLOAT), bytes(4, &0.0f32.to_le_bytes()), bytes(8, b"zero")].concat(),
            ),
            bytes(11, &value("input_ids", INT64, &["batch", "sequence"])),
            bytes(11, &value("attention_mask", INT64, &["batch", "sequence"])),
            bytes(12, &value("last_hidden_state", FLOAT, &["batch", "sequence", "2"])),
        ]
        .concat();
        let opset = number(2, 13);
        let model = [number(1, 8), bytes(7, &graph), bytes(8, &opset)].concat();
        (model, weights)
    }
}
