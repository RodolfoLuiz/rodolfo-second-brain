#![cfg(test)]

mod support;

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use adapter_embeddings::{Disk, DownloadError, ModelStore, SystemDisk, bge_m3};
use support::{Files, Hub, hub, spec};
use tempfile::TempDir;

fn files() -> Files {
    let weights: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
    [
        ("onnx/model.onnx", b"graph".to_vec()),
        ("onnx/model.onnx_data", weights),
        ("tokenizer.json", b"{\"tokens\":1}".to_vec()),
        ("config.json", b"{}".to_vec()),
        ("special_tokens_map.json", b"{}".to_vec()),
        ("tokenizer_config.json", b"{}".to_vec()),
    ]
    .map(|(path, content)| (path.to_owned(), content))
    .to_vec()
}

fn setup() -> (TempDir, Hub, ModelStore) {
    let dir = tempfile::tempdir().expect("dir");
    let hub = hub(files());
    let store = ModelStore::new(
        dir.path().to_path_buf(),
        spec(&files(), 2),
        &hub.url,
        Arc::new(SystemDisk),
    )
    .with_chunk(64 << 10);
    (dir, hub, store)
}

fn run(store: &ModelStore) -> Result<(), DownloadError> {
    store.download(&AtomicBool::new(false), &mut |_, _| {})
}

fn weights(store: &ModelStore) -> Vec<u8> {
    std::fs::read(store.path("onnx/model.onnx_data")).expect("weights")
}

#[test]
fn baixa_confere_e_so_entao_considera_o_modelo_instalado() {
    let (_dir, hub, store) = setup();
    assert!(!store.installed());
    let mut seen = Vec::new();

    store
        .download(&AtomicBool::new(false), &mut |done, total| seen.push((done, total)))
        .expect("download");

    assert!(store.installed());
    assert_eq!(weights(&store), files()[1].1);
    let total = store.spec().size();
    assert_eq!(seen.last(), Some(&(total, total)));
    let asked = hub.requests.lock().expect("requests").len();
    run(&store).expect("nothing left");
    assert_eq!(hub.requests.lock().expect("requests").len(), asked);
}

#[test]
fn download_interrompido_guarda_o_que_veio_e_continua_dali() {
    let (_dir, hub, store) = setup();
    hub.faults.lock().expect("faults").cut_after = Some(1000);
    assert_eq!(run(&store), Err(DownloadError::Offline));
    assert!(!store.installed());

    hub.faults.lock().expect("faults").cut_after = None;
    hub.requests.lock().expect("requests").clear();
    run(&store).expect("resumed");

    assert!(store.installed());
    assert_eq!(weights(&store), files()[1].1);
    let requests = hub.requests.lock().expect("requests");
    let first = requests
        .iter()
        .find(|(path, _)| path.ends_with("model.onnx_data"))
        .expect("asked");
    assert_eq!(first.1.as_deref(), Some("bytes=1000-66535"));
}

#[test]
fn servidor_que_ignora_o_pedaco_faz_o_arquivo_recomecar() {
    let (_dir, hub, store) = setup();
    hub.faults.lock().expect("faults").cut_after = Some(1000);
    assert_eq!(run(&store), Err(DownloadError::Offline));

    let mut faults = hub.faults.lock().expect("faults");
    (faults.cut_after, faults.ignore_range) = (None, true);
    drop(faults);
    run(&store).expect("restarted");

    assert_eq!(weights(&store), files()[1].1);
}

#[test]
fn arquivo_corrompido_no_download_e_descartado_e_pode_ser_tentado_de_novo() {
    for broken in ["onnx/model.onnx_data", "config.json"] {
        let dir = tempfile::tempdir().expect("dir");
        let mut served = files();
        let content = &mut served.iter_mut().find(|(path, _)| path == broken).expect("file").1;
        content[0] ^= 1;
        let wrong = hub(served);
        let store = ModelStore::new(
            dir.path().to_path_buf(),
            spec(&files(), 2),
            &wrong.url,
            Arc::new(SystemDisk),
        );

        assert_eq!(run(&store), Err(DownloadError::Corrupt(broken.to_owned())));
        assert!(!store.installed());
        assert!(!store.path(broken).exists());
        assert!(!store.partial(broken).exists());
    }
}

#[test]
fn arquivo_instalado_que_estragou_e_descartado_na_conferencia() {
    let (_dir, _hub, store) = setup();
    run(&store).expect("download");
    let mut broken = weights(&store);
    broken[10] ^= 1;
    std::fs::write(store.path("onnx/model.onnx_data"), broken).expect("damage");

    assert_eq!(
        store.verify(),
        Err(DownloadError::Corrupt("onnx/model.onnx_data".to_owned()))
    );

    assert!(!store.installed());
    assert!(!store.path("onnx/model.onnx_data").exists());
    assert!(store.path("tokenizer.json").exists(), "the good files stay");
    run(&store).expect("again");
    assert_eq!(store.verify(), Ok(()));
}

#[test]
fn arquivo_truncado_nao_conta_como_instalado() {
    let (_dir, _hub, store) = setup();
    run(&store).expect("download");
    std::fs::write(store.path("tokenizer.json"), b"{").expect("truncate");

    assert!(!store.installed());
}

struct Full;

impl Disk for Full {
    fn reserve(&self, _folder: &Path, _bytes: u64) -> io::Result<()> {
        Err(io::ErrorKind::StorageFull.into())
    }
}

#[test]
fn sem_espaco_o_download_nem_comeca() {
    let dir = tempfile::tempdir().expect("dir");
    let hub = hub(files());
    let store = ModelStore::new(dir.path().to_path_buf(), spec(&files(), 2), &hub.url, Arc::new(Full));

    assert_eq!(run(&store), Err(DownloadError::NoSpace));

    assert!(hub.requests.lock().expect("requests").is_empty());
}

#[test]
fn o_disco_real_reserva_o_espaco_sem_deixar_arquivo() {
    let dir = tempfile::tempdir().expect("dir");

    SystemDisk.reserve(dir.path(), 1 << 20).expect("room");
    let refused = SystemDisk.reserve(dir.path(), 1 << 60);

    assert!(refused.is_err());
    assert_eq!(std::fs::read_dir(dir.path()).expect("list").count(), 0);
}

#[test]
fn cancelar_para_o_download_e_guarda_o_parcial() {
    let (_dir, _hub, store) = setup();
    let cancel = AtomicBool::new(false);

    let done = store.download(&cancel, &mut |done, _| {
        if done > 70_000 {
            cancel.store(true, Ordering::SeqCst);
        }
    });

    assert_eq!(done, Err(DownloadError::Cancelled));
    assert!(!store.installed());
    let kept = std::fs::metadata(store.partial("onnx/model.onnx_data"))
        .expect("partial")
        .len();
    assert!(kept > 0 && kept < 200_000, "{kept}");
    store.remove().expect("discard");
    assert!(!store.partial("onnx/model.onnx_data").exists());
}

#[test]
fn sem_rede_ou_com_erro_do_servidor_nada_e_instalado() {
    let dir = tempfile::tempdir().expect("dir");
    let closed = ModelStore::new(
        dir.path().to_path_buf(),
        spec(&files(), 2),
        "http://127.0.0.1:1",
        Arc::new(SystemDisk),
    );
    assert_eq!(run(&closed), Err(DownloadError::Offline));
    assert!(!closed.installed());

    let (_dir, hub, store) = setup();
    hub.faults.lock().expect("faults").status = Some(503);
    assert_eq!(run(&store), Err(DownloadError::Server(503)));
    assert!(!store.installed());
}

#[test]
fn o_modelo_fixado_tem_revisao_tamanhos_e_resumos_completos() {
    let spec = bge_m3();

    assert_eq!(
        (spec.dimensions, spec.revision.len(), spec.license.as_str()),
        (1024, 40, "MIT")
    );
    assert_eq!(spec.size(), 2_284_711_286);
    for file in spec.files() {
        let (digits, expected) = match &file.digest {
            adapter_embeddings::Digest::Sha256(hex) => (hex, 64),
            adapter_embeddings::Digest::GitBlob(hex) => (hex, 40),
        };
        assert!(
            digits.len() == expected && digits.chars().all(|c| c.is_ascii_hexdigit()),
            "{}",
            file.path
        );
    }
}

#[test]
fn conexao_parada_acaba_no_tempo_sem_dados_e_guarda_o_parcial() {
    let (_dir, hub, store) = setup();
    let store = store.with_idle(Duration::from_millis(400));
    hub.faults.lock().expect("faults").stall_after = Some(1000);
    let started = Instant::now();

    assert_eq!(run(&store), Err(DownloadError::Offline));

    assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
    let partial = std::fs::metadata(store.partial("onnx/model.onnx_data")).expect("partial");
    assert_eq!(partial.len(), 1000);
}

#[test]
fn cancelar_vale_na_hora_com_a_conexao_parada() {
    let (_dir, hub, store) = setup();
    hub.faults.lock().expect("faults").stall_after = Some(1000);
    let cancel = AtomicBool::new(false);
    let started = Instant::now();

    let done = std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(500));
            cancel.store(true, Ordering::SeqCst);
        });
        store.download(&cancel, &mut |_, _| {})
    });

    assert_eq!(done, Err(DownloadError::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
}

#[test]
fn conexao_lenta_mas_viva_nao_e_interrompida() {
    let (_dir, hub, store) = setup();
    let store = store.with_idle(Duration::from_millis(600));
    hub.faults.lock().expect("faults").trickle = Some((8, Duration::from_millis(100)));
    let started = Instant::now();

    run(&store).expect("download");

    assert!(
        started.elapsed() > Duration::from_millis(1800),
        "longer than the idle limit"
    );
    assert!(store.installed());
}
