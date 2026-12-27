#![cfg(test)]

mod support;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use adapter_embeddings::{Device, LocalEmbedder, ModelStore, SystemDisk, with_fallback};
use brain::{EmbedError, Embedder};
use support::onnx::model;
use support::{Files, hub, spec};
use tempfile::TempDir;

fn files() -> Files {
    files_normalizing("null")
}

fn files_normalizing(normalizer: &str) -> Files {
    let (graph, weights) = model();
    let tokenizer = format!(
        r#"{{"version":"1.0","truncation":null,"padding":null,"added_tokens":[],"normalizer":{normalizer},
        "pre_tokenizer":{{"type":"Whitespace"}},"post_processor":null,"decoder":null,
        "model":{{"type":"WordLevel","vocab":{{"[PAD]":0,"[UNK]":1,"um":3,"dois":4}},"unk_token":"[UNK]"}}}}"#
    );
    [
        ("onnx/model.onnx", graph),
        ("onnx/model.onnx_data", weights),
        ("tokenizer.json", tokenizer.into_bytes()),
        ("config.json", br#"{"pad_token_id":0}"#.to_vec()),
        ("special_tokens_map.json", b"{}".to_vec()),
        (
            "tokenizer_config.json",
            br#"{"model_max_length":64,"pad_token":"[PAD]"}"#.to_vec(),
        ),
    ]
    .map(|(path, content)| (path.to_owned(), content))
    .to_vec()
}

fn installed(files: &Files) -> (TempDir, Arc<ModelStore>) {
    let dir = tempfile::tempdir().expect("dir");
    let hub = hub(files.clone());
    let store = ModelStore::new(dir.path().to_path_buf(), spec(files, 2), &hub.url, Arc::new(SystemDisk));
    store
        .download(&AtomicBool::new(false), &mut |_, _| {})
        .expect("download");
    (dir, Arc::new(store))
}

fn texts(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

// The tiny graph answers each token with its id and a constant kept outside the graph, 4.
fn assert_vector(found: &[f32], first: f32) {
    let length = first.hypot(4.0);
    let expected = [first / length, 4.0 / length];
    assert!(
        found.len() == 2 && found.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-5),
        "{found:?} != {expected:?}"
    );
}

#[test]
fn carrega_so_no_primeiro_uso_calcula_de_verdade_e_libera_a_memoria() {
    let (_dir, store) = installed(&files());
    let embedder = LocalEmbedder::new(store, Device::Cpu);
    assert_eq!(embedder.installed().map(|model| model.dimensions), Some(2));
    assert_eq!(embedder.loaded_on(), None);
    assert_eq!(embedder.embed(&[]), Ok(Vec::new()));
    assert_eq!(embedder.loaded_on(), None);

    let vectors = embedder.embed(&texts(&["um", "dois um"])).expect("vectors");

    assert_vector(&vectors[0], 3.0);
    assert_vector(&vectors[1], 4.0);
    assert_eq!(embedder.loaded_on(), Some(Device::Cpu));

    embedder.release();
    assert_eq!(embedder.loaded_on(), None);
    let again = embedder.embed(&texts(&["um"])).expect("loaded again");
    assert_vector(&again[0], 3.0);
}

#[test]
fn um_tokenizador_com_expressao_regular_carrega_e_a_aplica() {
    let normalizer = r#"{"type":"Replace","pattern":{"Regex":"[0-9]+"},"content":"um"}"#;
    let (_dir, store) = installed(&files_normalizing(normalizer));
    let embedder = LocalEmbedder::new(store, Device::Cpu);

    let vectors = embedder.embed(&texts(&["2026"])).expect("vectors");

    assert_vector(&vectors[0], 3.0);
}

#[test]
fn pedindo_a_placa_o_calculo_sai_por_ela_ou_pela_cpu() {
    let (_dir, store) = installed(&files());
    let embedder = LocalEmbedder::new(store, Device::DirectMl);

    let vectors = embedder.embed(&texts(&["um"])).expect("vectors");

    assert_vector(&vectors[0], 3.0);
    assert!(embedder.loaded_on().is_some());
}

#[test]
fn sem_placa_o_carregamento_cai_para_a_cpu() {
    let mut tried = Vec::new();
    let loaded = with_fallback(Device::DirectMl, |device| {
        tried.push(device);
        match device {
            Device::DirectMl => Err("sem placa"),
            Device::Cpu => Ok("sessão"),
        }
    });

    assert_eq!(loaded, Ok((Device::Cpu, "sessão")));
    assert_eq!(tried, [Device::DirectMl, Device::Cpu]);
    assert_eq!(with_fallback(Device::Cpu, |_| Err::<(), _>("falhou")), Err("falhou"));
}

#[test]
fn sem_modelo_instalado_nao_ha_vetores_nem_erro_de_outro_tipo() {
    let dir = tempfile::tempdir().expect("dir");
    let store = ModelStore::new(
        dir.path().to_path_buf(),
        spec(&files(), 2),
        "http://127.0.0.1:1",
        Arc::new(SystemDisk),
    );
    let embedder = LocalEmbedder::new(Arc::new(store), Device::DirectMl);

    assert_eq!(embedder.installed(), None);
    assert_eq!(embedder.embed(&texts(&["um"])), Err(EmbedError::Missing));
}

#[test]
fn arquivo_estragado_depois_de_instalado_e_descartado_ao_carregar() {
    let (_dir, store) = installed(&files());
    let graph = store.path("onnx/model.onnx");
    let mut bytes = std::fs::read(&graph).expect("graph");
    bytes.iter_mut().for_each(|byte| *byte = 0xff);
    std::fs::write(&graph, bytes).expect("damage");
    let embedder = LocalEmbedder::new(Arc::clone(&store), Device::Cpu);

    assert_eq!(embedder.embed(&texts(&["um"])), Err(EmbedError::Corrupt));

    assert!(!graph.exists());
    assert_eq!(embedder.installed(), None);
}
