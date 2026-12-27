#![cfg(test)]

mod support;

use std::collections::BTreeMap;
use std::sync::PoisonError;
use std::time::Duration;

use adapter_google::{Cancellation, DriveStore, Endpoints, Feature, GoogleAuth};
use backup::{
    BackupError, BackupId, BackupLog, BackupStore, Backups, Completed, Destination, Failure, Object, Ports, RunState,
    StoreError, digest,
};
use kernel::{BlobStore, UuidV7};
use support::{CHUNK, World};
use testkit::{FakeSnapshotSource, InMemoryBackupLog, InMemoryBlobs, SequentialIds, StoredFile, backup_store_contract};

fn contract_store() -> (impl Fn() -> DriveStore, World) {
    let world = World::connected();
    let shared = world.clone();
    (move || shared.store(), world)
}

backup_store_contract!(contract_store());

fn id(number: u8) -> BackupId {
    BackupId::from(UuidV7::from_parts(u64::from(number), [number; 10]))
}

fn large() -> Vec<u8> {
    (0..CHUNK * 3 + 500).map(|n| (n % 251) as u8).collect()
}

fn blob(bytes: &[u8]) -> Object {
    Object::Blob(digest(&bytes.to_vec()).expect("digest"))
}

fn contents(world: &World) -> Vec<StoredFile> {
    let all = world.google.files();
    all.into_iter()
        .filter(|file| file.mime != "application/vnd.google-apps.folder")
        .collect()
}

fn folders(world: &World) -> Vec<StoredFile> {
    let all = world.google.files();
    all.into_iter()
        .filter(|file| file.mime == "application/vnd.google-apps.folder")
        .collect()
}

fn count(world: &World, method: &str, prefix: &str) -> usize {
    let all = world.google.requests();
    all.iter()
        .filter(|request| request.method == method && request.path.starts_with(prefix))
        .count()
}

fn sessions(world: &World) -> usize {
    count(world, "POST", "/upload/")
}

#[test]
fn envia_em_partes_para_uma_pasta_propria_com_metadados() {
    let world = World::connected();
    let bytes = large();

    world.store().put(Object::Database(id(1)), &bytes).expect("put");

    let folder = &folders(&world)[0];
    assert_eq!(folder.name, "rodolfo-second-brain-backup");
    let file = &contents(&world)[0];
    assert_eq!(file.parents, std::slice::from_ref(&folder.id));
    assert_eq!(file.content, bytes);
    assert_eq!(file.properties["rsbApp"], "backup");
    assert_eq!(file.properties["rsbKey"], format!("database:{}", id(1)));
    assert!(
        file.properties
            .iter()
            .all(|(key, value)| key.len() + value.len() <= 124)
    );
    assert_eq!(count(&world, "PUT", "/session/"), 4);
}

#[test]
fn arquivo_vazio_tambem_e_enviado() {
    let world = World::connected();
    let bytes = Vec::new();

    world.store().put(blob(&bytes), &bytes).expect("put");

    assert_eq!(world.store().size(blob(&bytes)), Ok(Some(0)));
}

#[test]
fn lista_percorre_todas_as_paginas() {
    let world = World::connected();
    let store = world.store();
    for number in 1..=7 {
        store.put(Object::Manifest(id(number)), &vec![number]).expect("put");
    }
    world.google.set_page_size(2);

    assert_eq!(world.store().list().expect("list").len(), 7);
}

#[test]
fn arquivos_sem_os_metadados_do_app_sao_ignorados_e_preservados() {
    let world = World::connected();
    let stranger = world.google.insert(StoredFile {
        name: format!("{}-manifest.json", id(1)),
        content: b"do usuario".to_vec(),
        ..StoredFile::default()
    });
    let store = world.store();
    let held = store.lock().expect("lock");

    assert_eq!(store.list(), Ok(Vec::new()));
    assert_eq!(store.size(Object::Manifest(id(1))), Ok(None));
    store.remove(Object::Manifest(id(1))).expect("remove");

    drop(held);
    assert!(contents(&world).iter().any(|file| file.id == stranger));
}

fn copy_of(world: &World, content: &[u8]) {
    let mut copy = contents(world)[0].clone();
    copy.id = String::new();
    copy.created = 0;
    copy.content = content.to_vec();
    world.google.insert(copy);
}

#[test]
fn duplicatas_prefere_a_copia_integra_e_as_limpa() {
    let world = World::connected();
    let bytes = b"imagem sintetica".to_vec();
    world.store().put(blob(&bytes), &bytes).expect("put");
    copy_of(&world, b"outra coisa");

    let store = world.store();
    assert_eq!(store.list().expect("list"), [blob(&bytes)]);
    assert_eq!(store.info(blob(&bytes)).expect("info").map(|info| info.size), Some(16));
    store.put(blob(&bytes), &bytes).expect("put");

    let left = contents(&world);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].content, bytes);
    assert_eq!(sessions(&world), 1);
}

#[test]
fn duplicatas_de_banco_valem_pela_mais_nova_e_somem_juntas() {
    let world = World::connected();
    let database = Object::Database(id(1));
    world.store().put(database, &b"antigo".to_vec()).expect("put");
    copy_of(&world, b"mais novo!");

    assert_eq!(world.store().size(database), Ok(Some(10)));
    world.store().remove(database).expect("remove");

    assert!(contents(&world).is_empty());
    assert_eq!(folders(&world).len(), 1);
}

#[test]
fn queda_no_meio_retoma_do_deslocamento_aceito() {
    let world = World::connected();
    let bytes = large();
    world.google.drop_upload_after(1000);

    world.store().put(blob(&bytes), &bytes).expect("put");

    assert_eq!(contents(&world)[0].content, bytes);
    assert_eq!(sessions(&world), 1);
    let requests = world.google.requests();
    let ranges: Vec<&str> = requests
        .iter()
        .filter_map(|request| request.headers.get("content-range").map(String::as_str))
        .collect();
    let total = bytes.len();
    assert!(ranges.contains(&format!("bytes */{total}").as_str()));
    assert!(ranges.contains(&format!("bytes 1000-{}/{total}", 1000 + CHUNK - 1).as_str()));
}

#[test]
fn nova_tentativa_continua_a_mesma_sessao() {
    let world = World::connected();
    let bytes = large();
    let store = world.store();
    world.google.drop_upload_after(CHUNK);
    world.google.respond("PUT /session", 500, "backendError", None, 50);
    assert_eq!(store.put(blob(&bytes), &bytes), Err(StoreError::Transient));
    assert!(contents(&world).is_empty());

    world.google.heal();
    store.put(blob(&bytes), &bytes).expect("put");

    assert_eq!(sessions(&world), 1);
    assert_eq!(contents(&world)[0].content, bytes);
}

#[test]
fn sessao_expirada_recomeca_com_outra_e_desiste_no_limite() {
    let world = World::connected();
    let bytes = large();
    world.google.expire_sessions(1);
    world.store().put(blob(&bytes), &bytes).expect("put");
    assert_eq!(sessions(&world), 2);

    world.google.expire_sessions(100);
    let outcome = world.store().put(Object::Database(id(1)), &bytes);

    assert_eq!(outcome, Err(StoreError::Transient));
    assert!(sessions(&world) <= 6);
}

#[test]
fn arquivo_parcial_nunca_e_aceito_e_o_anterior_permanece() {
    let world = World::connected();
    let database = Object::Database(id(1));
    world.store().put(database, &b"anterior".to_vec()).expect("put");
    world.google.truncate_upload("database");

    let outcome = world.store().put(database, &large());

    assert_eq!(outcome, Err(StoreError::Mismatch));
    let left = contents(&world);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].content, b"anterior");
}

#[test]
fn hash_divergente_e_recusado() {
    let world = World::connected();
    world.google.corrupt_next_upload();

    let outcome = world.store().put(Object::Database(id(1)), &large());

    assert_eq!(outcome, Err(StoreError::Mismatch));
    assert!(contents(&world).is_empty());
}

#[test]
fn hash_que_demora_e_consultado_de_novo() {
    let world = World::connected();
    world.google.hide_checksums(2);

    world.store().put(Object::Database(id(1)), &large()).expect("put");

    assert!(!world.wait.waits().is_empty());
    assert_eq!(
        count(&world, "GET", "/drive/v3/files/arquivo"),
        count_folder_checks(&world) + 2
    );
}

fn count_folder_checks(world: &World) -> usize {
    let folder = folders(world)[0].id.clone();
    count(world, "GET", &format!("/drive/v3/files/{folder}"))
}

#[test]
fn sem_hash_o_conteudo_e_baixado_para_conferir() {
    let world = World::connected();
    world.google.hide_checksums(usize::MAX);
    let bytes = large();

    world.store().put(Object::Database(id(1)), &bytes).expect("put");
    let info = world
        .store()
        .info(Object::Database(id(1)))
        .expect("info")
        .expect("found");
    assert_eq!(info.sha256, digest(&bytes).expect("digest"));

    world.google.corrupt_next_upload();
    let outcome = world.store().put(Object::Database(id(2)), &bytes);
    assert_eq!(outcome, Err(StoreError::Mismatch));
}

#[test]
fn drive_cheio_vira_sem_espaco_e_nada_e_apagado() {
    let world = World::connected();
    let store = world.store();
    store.put(Object::Database(id(1)), &b"anterior".to_vec()).expect("put");
    world.google.set_quota(100);

    let outcome = store.put(Object::Database(id(2)), &large());

    assert_eq!(outcome, Err(StoreError::Full));
    assert_eq!(count(&world, "DELETE", "/"), 0);
    assert!(world.wait.waits().is_empty());
}

#[test]
fn limite_de_requisicoes_respeita_retry_after() {
    let world = World::connected();
    world
        .google
        .respond("GET /drive/v3/files", 429, "rateLimitExceeded", Some("7"), 1);

    world.store().list().expect("list");

    assert_eq!(world.wait.waits(), [Duration::from_secs(7)]);
}

#[test]
fn erros_temporarios_tem_recuo_exponencial_com_limite() {
    let world = World::connected();
    world.google.respond("GET /drive", 503, "backendError", None, 100);

    assert_eq!(world.store().list(), Err(StoreError::Transient));

    let waits = world.wait.waits();
    assert_eq!(waits.len(), 5);
    for (step, wait) in waits.iter().enumerate() {
        let base = Duration::from_secs(1 << step);
        assert!(*wait >= base && *wait <= base + Duration::from_secs(1), "{waits:?}");
    }
}

#[test]
fn retry_after_longo_demais_encerra_a_tentativa() {
    let world = World::connected();
    world
        .google
        .respond("GET /drive", 429, "rateLimitExceeded", Some("86400"), 1);

    assert_eq!(world.store().list(), Err(StoreError::Transient));
    assert!(world.wait.waits().is_empty());
}

#[test]
fn recusas_403_sao_distinguidas_pelo_motivo() {
    let world = World::connected();
    world
        .google
        .respond("GET /drive", 403, "userRateLimitExceeded", None, 1);
    assert_eq!(world.store().list(), Ok(Vec::new()));
    assert_eq!(world.wait.waits().len(), 1);

    world
        .google
        .respond("GET /drive", 403, "appNotAuthorizedToFile", None, 1);
    assert_eq!(world.store().list(), Err(StoreError::Denied));
    assert_eq!(world.wait.waits().len(), 1);
}

#[test]
fn token_expirado_no_meio_do_envio_e_renovado() {
    let world = World::connected();
    let bytes = large();
    world.google.expire_access_token_after(4);

    world.store().put(blob(&bytes), &bytes).expect("put");

    assert_eq!(contents(&world)[0].content, bytes);
    assert_eq!(count(&world, "POST", "/token"), 2);
}

#[test]
fn acesso_revogado_no_meio_pede_reconexao() {
    let world = World::connected();
    let store = world.store();
    store.list().expect("list");
    world.google.revoke_all();

    let outcome = store.put(Object::Database(id(1)), &large());

    assert_eq!(outcome, Err(StoreError::Disconnected));
    assert_eq!(count(&world, "POST", "/token"), 2);
}

#[test]
fn so_a_conexao_de_backup_vale_para_o_drive() {
    let world = World::new();
    world.connect(Feature::Calendar);

    assert_eq!(world.store().list(), Err(StoreError::Disconnected));
    assert_eq!(count(&world, "GET", "/drive"), 0);
}

#[test]
fn pasta_apagada_ou_na_lixeira_e_recriada() {
    let world = World::connected();
    let store = world.store();
    store.put(Object::Manifest(id(1)), &vec![1]).expect("put");
    world.google.delete(&folders(&world)[0].id);
    assert_eq!(world.store().list(), Ok(Vec::new()));
    store.put(Object::Manifest(id(2)), &vec![2]).expect("put");

    let folder = folders(&world)[0].id.clone();
    world.google.update(&folder, |folder| folder.trashed = true);
    store.put(Object::Manifest(id(3)), &vec![3]).expect("put");

    assert_eq!(world.store().list(), Ok(vec![Object::Manifest(id(3))]));
}

#[test]
fn sessao_em_outro_endereco_nao_recebe_dados_nem_token() {
    let world = World::connected();
    world.google.redirect_sessions_elsewhere();

    let outcome = world.store().put(Object::Database(id(1)), &large());

    assert!(matches!(outcome, Err(StoreError::Failed(_))), "{outcome:?}");
    assert_eq!(count(&world, "PUT", "/session/"), 0);
}

#[test]
fn sem_rede_o_destino_fica_indisponivel() {
    let world = World::connected();
    world.auth.access_token(Feature::Backup).expect("token");
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.local_addr().expect("address").port()
    };
    let auth = GoogleAuth::new(
        Endpoints::loopback(port),
        "cliente-de-teste".to_owned(),
        world.secrets.clone(),
        world.clock.clone(),
    );
    let store = DriveStore::new(auth, world.clock.clone(), world.wait.clone());

    assert_eq!(store.lock().map(drop), Err(StoreError::Unavailable));
    assert_eq!(store.list(), Err(StoreError::Unavailable));
}

#[test]
fn trava_vale_entre_instalacoes_ate_vencer() {
    let world = World::connected();
    let first = world.store();
    let second = world.store();
    let held = first.lock().expect("lock");
    assert_eq!(second.lock().map(drop), Err(StoreError::Busy));

    world.clock.advance(time::Duration::hours(2));
    let taken = second.lock().expect("expired lease");
    drop(taken);
    drop(held);

    assert!(contents(&world).is_empty());
    assert!(world.store().lock().is_ok());
}

#[test]
fn trava_e_renovada_durante_um_envio_longo() {
    let world = World::connected();
    let first = world.store();
    let _held = first.lock().expect("lock");
    world.clock.advance(time::Duration::minutes(50));
    first.put(Object::Database(id(1)), &large()).expect("put");
    world.clock.advance(time::Duration::minutes(50));

    assert_eq!(world.store().lock().map(drop), Err(StoreError::Busy));
}

#[test]
fn listagem_atrasada_nao_esconde_o_que_acabou_de_ser_gravado() {
    let world = World::connected();
    let store = world.store();
    let _held = store.lock().expect("lock");
    world.google.freeze_listing();

    store.put(Object::Manifest(id(1)), &vec![1]).expect("put");

    assert_eq!(store.list(), Ok(vec![Object::Manifest(id(1))]));
    assert_eq!(store.size(Object::Manifest(id(1))), Ok(Some(1)));
}

#[test]
fn cancelamento_interrompe_o_envio_e_nao_trava_a_limpeza() {
    let world = World::connected();
    let cancel = Cancellation::default();
    let store = world.store().with_cancellation(cancel.clone());
    store.put(Object::Manifest(id(1)), &vec![1]).expect("put");
    *world.wait.cancel.lock().unwrap_or_else(PoisonError::into_inner) = Some(cancel.clone());
    world.google.respond("PUT /session", 503, "backendError", None, 100);

    assert!(store.put(Object::Database(id(1)), &large()).is_err());

    assert_eq!(world.wait.waits().len(), 1);
    store.remove(Object::Manifest(id(1))).expect("remove");
}

struct Drive {
    world: World,
    source: FakeSnapshotSource,
    blobs: InMemoryBlobs,
    log: InMemoryBackupLog,
    ids: SequentialIds,
}

impl Drive {
    fn new() -> Self {
        let drive = Self {
            world: World::connected(),
            source: FakeSnapshotSource::default(),
            blobs: InMemoryBlobs::default(),
            log: InMemoryBackupLog::default(),
            ids: SequentialIds::default(),
        };
        let hash = drive.blobs.put(b"imagem sintetica").expect("blob");
        drive.source.set(b"banco sintetico", &[hash]);
        drive
    }

    fn run(&self) -> Result<Completed, BackupError> {
        let store = self.world.store();
        let ports = Ports {
            source: &self.source,
            blobs: &self.blobs,
            store: &store,
            log: &self.log,
            clock: &*self.world.clock,
            ids: &self.ids,
        };
        Backups::new(ports, "0.1.0").run(&|| false)
    }

    fn keys(&self) -> BTreeMap<String, usize> {
        let mut found = BTreeMap::new();
        for file in contents(&self.world) {
            *found.entry(file.properties["rsbKey"].clone()).or_insert(0) += 1;
        }
        found
    }
}

#[test]
fn arquivo_incompleto() {
    let drive = Drive::new();
    drive.run().expect("first");
    let last = drive.log.last_completed(Destination::Drive).expect("log");
    let kept = drive.keys();
    drive.world.clock.advance(time::Duration::days(1));
    drive.world.google.truncate_upload("database");

    let outcome = drive.run();

    assert_eq!(outcome, Err(BackupError::Store(StoreError::Mismatch)));
    let states: Vec<RunState> = drive.log.runs().expect("runs").iter().map(|run| run.state).collect();
    assert_eq!(states, [RunState::Completed, RunState::Failed(Failure::Verification)]);
    assert_eq!(drive.log.last_completed(Destination::Drive), Ok(last));
    assert_eq!(drive.keys(), kept);
}

#[test]
fn onze_backups_no_drive_deixam_dez_sem_duplicatas() {
    let drive = Drive::new();
    for _ in 0..11 {
        drive.run().expect("run");
        drive.world.clock.advance(time::Duration::days(1));
    }

    let keys = drive.keys();
    assert!(keys.values().all(|copies| *copies == 1), "{keys:?}");
    assert_eq!(keys.keys().filter(|key| key.starts_with("database:")).count(), 10);
    assert_eq!(keys.len(), 21);
}

#[test]
fn envio_retomado_que_termina_na_lixeira_nao_vale() {
    let world = World::connected();
    let bytes = large();
    let store = world.store();
    world.google.drop_upload_after(CHUNK);
    world.google.respond("PUT /session", 500, "backendError", None, 50);
    assert_eq!(store.put(blob(&bytes), &bytes), Err(StoreError::Transient));
    world.google.heal();
    let folder = folders(&world)[0].id.clone();
    world.google.update(&folder, |folder| folder.trashed = true);

    assert_eq!(store.put(blob(&bytes), &bytes), Err(StoreError::Transient));
    store.put(blob(&bytes), &bytes).expect("new folder");

    assert_eq!(world.store().list(), Ok(vec![blob(&bytes)]));
}
