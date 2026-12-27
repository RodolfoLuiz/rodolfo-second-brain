#![cfg(test)]

mod support;

use std::sync::{Mutex, PoisonError};

use adapter_google::Feature;
use backup::{BackupStore, Object, digest};
use kernel::Secret;
use support::{CHUNK, World};

struct Capture(Mutex<Vec<String>>);

impl log::Log for Capture {
    fn enabled(&self, _metadata: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let line = record.args().to_string();
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push(line);
    }

    fn flush(&self) {}
}

static CAPTURE: Capture = Capture(Mutex::new(Vec::new()));

#[test]
fn nenhum_token_codigo_ou_segredo_aparece_em_log_ou_erro() {
    log::set_logger(&CAPTURE).expect("logger");
    log::set_max_level(log::LevelFilter::Trace);
    let world = World::new();
    let secret = Secret::new("segredo-sentinela".to_owned());
    world.auth.set_client_secret(Some(&secret)).expect("vault");
    world.connect(Feature::Backup);
    let store = world.store();
    let bytes = vec![7; CHUNK * 2 + 10];
    let object = Object::Blob(digest(&bytes).expect("digest"));
    world.google.drop_upload_after(1000);
    store.put(object, &bytes).expect("put");
    world.google.respond("GET /drive", 403, "segredo-sentinela", None, 1);
    let refused = store.list().expect_err("refused");
    world.google.revoke_all();
    let revoked = store.size(object).expect_err("revoked");
    world.auth.disconnect(Feature::Backup).expect("disconnect");

    let lines = CAPTURE.0.lock().unwrap_or_else(PoisonError::into_inner).join("\n");
    assert!(!lines.is_empty());
    let shown = format!("{lines} {refused} {refused:?} {revoked} {revoked:?}");
    assert!(!shown.contains("sentinela"), "{shown}");
}
