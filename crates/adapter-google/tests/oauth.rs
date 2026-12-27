#![cfg(test)]

mod support;

use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use adapter_google::{
    AuthError, Browser, BrowserFailed, Cancellation, Disconnection, Endpoints, Feature, GoogleAuth, Status,
};
use kernel::{Secret, SecretStore};
use support::{TIMEOUT, World, send};
use testkit::Recorded;

const DRIVE: &str = "https://www.googleapis.com/auth/drive.file";
const CALENDAR: &str = "https://www.googleapis.com/auth/calendar.readonly";

fn requests(world: &World, path: &str) -> Vec<Recorded> {
    let all = world.google.requests();
    all.into_iter().filter(|request| request.path == path).collect()
}

fn body(request: &Recorded) -> String {
    String::from_utf8_lossy(&request.body).into_owned()
}

fn parameter(url: &str, key: &str) -> String {
    let query = url.split_once('?').expect("query").1;
    let found = query.split('&').find_map(|pair| pair.strip_prefix(&format!("{key}=")));
    found.unwrap_or_default().to_owned()
}

fn attempt(world: &World, browser: &dyn Browser, timeout: Duration) -> Result<(), AuthError> {
    world
        .auth
        .connect(Feature::Backup, browser, &Cancellation::default(), timeout)
}

#[test]
fn autorizacao_concluida_usa_pkce_estado_e_retorno_local() {
    let world = World::new();
    let browser = world.browser();

    attempt(&world, &browser, TIMEOUT).expect("connect");

    let url = browser.url();
    assert_eq!(parameter(&url, "code_challenge_method"), "S256");
    assert_eq!(parameter(&url, "code_challenge").len(), 43);
    assert!(parameter(&url, "state").len() >= 43);
    assert_eq!(parameter(&url, "response_type"), "code");
    assert!(parameter(&url, "redirect_uri").starts_with("http%3A%2F%2F127.0.0.1%3A"));
    assert!(body(&requests(&world, "/token")[0]).contains("code_verifier="));
    assert_eq!(world.auth.status(Feature::Backup), Ok(Status::Connected));
    assert!(browser.pages()[0].starts_with("HTTP/1.1 200"));
    let redirect = browser.redirects.lock().unwrap_or_else(PoisonError::into_inner)[0].clone();
    let port = redirect.split(':').nth(2).and_then(|rest| rest.split('/').next());
    let address = format!("127.0.0.1:{}", port.expect("port"));
    assert!(std::net::TcpStream::connect(address).is_err());
}

#[test]
fn cada_funcao_pede_e_guarda_so_o_proprio_escopo() {
    let world = World::new();
    let backup = world.browser();
    attempt(&world, &backup, TIMEOUT).expect("backup");
    assert_eq!(world.auth.status(Feature::Calendar), Ok(Status::Disconnected));

    let calendar = world.browser();
    world
        .auth
        .connect(Feature::Calendar, &calendar, &Cancellation::default(), TIMEOUT)
        .expect("calendar");

    let encoded = |scope: &str| scope.replace(':', "%3A").replace('/', "%2F");
    assert_eq!(parameter(&backup.url(), "scope"), encoded(DRIVE));
    assert_eq!(parameter(&calendar.url(), "scope"), encoded(CALENDAR));
    assert!(!calendar.url().contains("include_granted_scopes"));
    assert_eq!(world.auth.status(Feature::Backup), Ok(Status::Connected));
    assert_eq!(world.auth.status(Feature::Calendar), Ok(Status::Connected));
}

#[test]
fn autorizacao_negada_deixa_desconectado() {
    let world = World::new();
    world.google.deny_consent();

    let denied = attempt(&world, &world.browser(), TIMEOUT);

    assert_eq!(denied, Err(AuthError::Denied));
    assert_eq!(world.auth.status(Feature::Backup), Ok(Status::Disconnected));
    assert_eq!(requests(&world, "/token").len(), 0);
}

#[test]
fn permissao_concedida_a_menos_e_recusada() {
    let world = World::new();
    world.google.grant_only(&[CALENDAR]);

    let partial = attempt(&world, &world.browser(), TIMEOUT);

    assert_eq!(partial, Err(AuthError::ScopeNotGranted));
    assert_eq!(world.auth.status(Feature::Backup), Ok(Status::Disconnected));
}

#[test]
fn estado_diferente_nunca_troca_o_codigo() {
    let world = World::new();
    world.google.answer_wrong_state();
    let browser = world.browser();

    let outcome = attempt(&world, &browser, Duration::from_millis(400));

    assert_eq!(outcome, Err(AuthError::TimedOut));
    assert_eq!(requests(&world, "/token").len(), 0);
    assert!(browser.pages()[0].starts_with("HTTP/1.1 400"));
}

struct Intruder<'a> {
    world: &'a World,
    answers: Mutex<Option<thread::JoinHandle<Vec<String>>>>,
}

impl Browser for Intruder<'_> {
    fn open(&self, url: &str) -> Result<(), BrowserFailed> {
        let redirect = self.world.google.authorize(url);
        let (base, query) = redirect.split_once('?').expect("query");
        let other = format!("{}/outro?{query}", base.trim_end_matches("/oauth/callback"));
        let reflected = format!("{base}?error=<sentinela>&state=errado");
        let answers = thread::spawn(move || {
            vec![
                send(&other, "GET", None),
                send(&redirect, "POST", None),
                send(&redirect, "GET", Some("atacante.example")),
                send(&reflected, "GET", None),
                send(&redirect, "GET", None),
            ]
        });
        *self.answers.lock().unwrap_or_else(PoisonError::into_inner) = Some(answers);
        Ok(())
    }
}

#[test]
fn servidor_de_retorno_aceita_so_o_caminho_esperado_e_nao_reflete_nada() {
    let world = World::new();
    let browser = Intruder {
        world: &world,
        answers: Mutex::default(),
    };

    attempt(&world, &browser, TIMEOUT).expect("connect");

    let handle = browser.answers.lock().unwrap_or_else(PoisonError::into_inner).take();
    let answers = handle.expect("thread").join().expect("join");
    let status: Vec<&str> = answers.iter().filter_map(|answer| answer.get(9..12)).collect();
    assert_eq!(status, ["404", "404", "404", "400", "200"]);
    assert!(answers.iter().all(|answer| !answer.contains("sentinela")));
}

struct Silent;

impl Browser for Silent {
    fn open(&self, _url: &str) -> Result<(), BrowserFailed> {
        Ok(())
    }
}

struct Broken;

impl Browser for Broken {
    fn open(&self, _url: &str) -> Result<(), BrowserFailed> {
        Err(BrowserFailed)
    }
}

#[test]
fn espera_tem_limite_cancelamento_e_falha_do_navegador() {
    let world = World::new();
    assert_eq!(
        attempt(&world, &Silent, Duration::from_millis(100)),
        Err(AuthError::TimedOut)
    );
    assert_eq!(attempt(&world, &Broken, TIMEOUT), Err(AuthError::Browser));

    let cancel = Cancellation::default();
    let canceller = cancel.clone();
    let waiting = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        canceller.cancel();
    });
    let outcome = world.auth.connect(Feature::Backup, &Silent, &cancel, TIMEOUT);
    waiting.join().expect("join");
    assert_eq!(outcome, Err(AuthError::Cancelled));
}

#[test]
fn token_de_acesso_expirado_e_renovado_uma_vez() {
    let world = World::connected();
    let first = world.auth.access_token(Feature::Backup).expect("token");
    let again = world.auth.access_token(Feature::Backup).expect("token");
    assert_eq!(first.expose(), again.expose());
    assert_eq!(requests(&world, "/token").len(), 1);

    world.clock.advance(time::Duration::hours(1));
    let renewed = world.auth.access_token(Feature::Backup).expect("token");

    assert_ne!(first.expose(), renewed.expose());
    assert_eq!(requests(&world, "/token").len(), 2);
}

#[test]
fn autorizacao_revogada_pede_reconexao_sem_insistir() {
    let world = World::connected();
    world.google.revoke_all();
    world.clock.advance(time::Duration::hours(2));

    for _ in 0..3 {
        let outcome = world.auth.access_token(Feature::Backup);
        assert_eq!(outcome.map(drop), Err(AuthError::Reconnect));
    }

    assert_eq!(requests(&world, "/token").len(), 2);
    assert_eq!(world.auth.status(Feature::Backup), Ok(Status::ReconnectRequired));
    world.connect(Feature::Backup);
    assert_eq!(world.auth.status(Feature::Backup), Ok(Status::Connected));
}

#[test]
fn falha_temporaria_na_renovacao_nao_desconecta() {
    let world = World::connected();
    world.clock.advance(time::Duration::hours(2));
    world.google.respond("POST /token", 503, "backendError", None, 1);

    let outcome = world.auth.access_token(Feature::Backup);

    assert_eq!(outcome.map(drop), Err(AuthError::Transient));
    assert_eq!(world.auth.status(Feature::Backup), Ok(Status::Connected));
}

#[test]
fn desconectar_revoga_no_google_e_apaga_do_cofre() {
    let world = World::connected();

    let outcome = world.auth.disconnect(Feature::Backup).expect("disconnect");

    assert_eq!(
        outcome,
        Disconnection {
            revoked: true,
            other_lost: None
        }
    );
    assert_eq!(requests(&world, "/revoke").len(), 1);
    assert!(world.google.issued_tokens().is_empty());
    assert_eq!(world.auth.status(Feature::Backup), Ok(Status::Disconnected));
    assert!(
        world
            .secrets
            .get("google.backup.refresh_token")
            .expect("vault")
            .is_none()
    );
}

#[test]
fn desconectar_sem_revogar_apaga_localmente_e_informa() {
    let world = World::connected();
    world.google.fail_revocation(503);

    let outcome = world.auth.disconnect(Feature::Backup).expect("disconnect");

    assert!(!outcome.revoked);
    assert_eq!(world.auth.status(Feature::Backup), Ok(Status::Disconnected));
    assert!(
        world
            .secrets
            .get("google.backup.refresh_token")
            .expect("vault")
            .is_none()
    );
}

#[test]
fn revogacao_que_derruba_a_outra_funcao_e_informada() {
    let world = World::connected();
    world.connect(Feature::Calendar);

    let outcome = world.auth.disconnect(Feature::Calendar).expect("disconnect");

    assert_eq!(outcome.other_lost, Some(Feature::Backup));
    assert_eq!(world.auth.status(Feature::Backup), Ok(Status::ReconnectRequired));
}

#[test]
fn segredo_do_cliente_vai_para_o_cofre_e_nada_aparece_no_debug() {
    let world = World::new();
    let secret = Secret::new("segredo-sentinela".to_owned());
    world.auth.set_client_secret(Some(&secret)).expect("vault");
    let browser = world.browser();
    attempt(&world, &browser, TIMEOUT).expect("connect");
    let access = world.auth.access_token(Feature::Backup).expect("token");

    assert!(body(&requests(&world, "/token")[0]).contains("client_secret=segredo-sentinela"));
    assert!(!browser.url().contains("segredo-sentinela"));
    let shown = format!("{:?} {access:?} {:?}", world.auth, world.store());
    assert!(!shown.contains("sentinela"), "{shown}");
}

#[test]
fn redirecionamento_nao_e_seguido() {
    let world = World::new();
    world.google.respond("POST /token", 302, "movido", None, 1);

    let outcome = attempt(&world, &world.browser(), TIMEOUT);

    assert_eq!(outcome, Err(AuthError::Rejected));
    assert_eq!(requests(&world, "/token").len(), 1);
}

#[test]
fn sem_rede_a_conexao_informa_indisponibilidade() {
    let world = World::new();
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

    let outcome = auth.connect(Feature::Backup, &world.browser(), &Cancellation::default(), TIMEOUT);

    assert_eq!(outcome, Err(AuthError::Unavailable));
}
