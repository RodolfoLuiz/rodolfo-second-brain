use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;

use serde_json::json;
use testkit::FakeGoogle;

use crate::harness::{App, Home, serial, wait_for};

pub fn open_backup(app: &mut App) {
    app.control('5');
    app.wait("document.getElementById('open-backup') !== null");
    app.tab_to("Backup e restauração");
    app.enter();
    app.wait_text("h1", "Backup e restauração");
}

fn press(app: &mut App, label: &str) {
    let ready = format!(
        "[...document.querySelectorAll('button')].some(b => !b.disabled && \
         (b.getAttribute('aria-label') || b.innerText).trim() === {})",
        json!(label)
    );
    app.wait(&ready);
    app.tab_to(label);
    app.enter();
}

fn confirm(app: &mut App, label: &str) {
    app.wait(&format!(
        "[...document.querySelectorAll('.overlay button')].some(b => b.innerText.trim() === {})",
        json!(label)
    ));
    app.tab_to(label);
    app.enter_and_leave();
}

pub fn fill(app: &mut App, id: &str, text: &str) {
    app.wait(&format!("document.getElementById('{id}') !== null"));
    app.page.eval(&format!("document.getElementById('{id}').focus()"));
    app.wait(&format!("document.activeElement?.id === '{id}'"));
    app.page.eval("document.activeElement.select()");
    app.type_text(text);
    app.tab();
}

fn study_with_note(app: &mut App, note: &str) {
    app.create_space("Estatística");
    app.open_space("Estatística");
    app.create_note(note);
}

fn titles(home: &Home) -> String {
    let all = "SELECT group_concat(title, ',') FROM (SELECT title FROM note ORDER BY title)";
    home.text(all).unwrap_or_default()
}

#[test]
fn backup_em_pasta_pela_tela_restaurar_reabre_e_permite_voltar() {
    let _serial = serial();
    let home = Home::new();
    let chosen = tempfile::tempdir().expect("chosen");
    let mut app = App::ready(&home);
    study_with_note(&mut app, "Antes do backup");
    open_backup(&mut app);
    app.wait_text("#google-status", "sem cliente OAuth");
    app.screenshot("01-sem-backup");

    fill(
        &mut app,
        "backup-folder",
        &home.path().join("data").display().to_string(),
    );
    press(&mut app, "Fazer backup agora");
    app.wait_text("#backup-report", "dentro da pasta de dados");
    app.screenshot("02-pasta-recusada");

    fill(&mut app, "backup-folder", &chosen.path().display().to_string());
    press(&mut app, "Fazer backup agora");
    app.wait_text("#backup-report", "Backup concluído em");
    app.wait_text("#last-folder", "/20");
    app.screenshot("03-backup-feito");

    app.control('1');
    app.wait("document.getElementById('spaces') !== null");
    app.open_space("Estatística");
    app.create_note("Depois do backup");
    open_backup(&mut app);
    press(&mut app, "Ver backups da pasta");
    app.wait("document.querySelector('.list button') !== null");
    app.page.eval("document.querySelector('.list button').click()");
    app.wait_text("#confirm-restore", "1 nota, 0 livros");
    app.wait("document.activeElement?.innerText === 'Cancelar'");
    app.screenshot("04-confirmar-restauracao");
    app.escape();
    app.wait("document.getElementById('confirm-restore') === null");
    app.wait_text("h1", "Backup e restauração");
    wait_for("both notes", || {
        (titles(&home) == "Antes do backup,Depois do backup").then_some(())
    });

    app.page.eval("document.querySelector('.list button').click()");
    app.wait("document.getElementById('restore-now') !== null");
    let mut app = app.relaunched(&home, |app| confirm(app, "Restaurar e reabrir"));

    app.wait_text("main", "Reconecte o Google");
    wait_for("the restored data", || {
        (titles(&home) == "Antes do backup").then_some(())
    });
    app.screenshot("05-restaurado");
    open_backup(&mut app);
    app.wait_text(".page", "Dados guardados antes de uma restauração");
    press(&mut app, "Voltar aos dados anteriores");
    app.wait("document.getElementById('confirm-revert') !== null");
    app.screenshot("06-confirmar-volta");
    let mut app = app.relaunched(&home, |app| confirm(app, "Voltar e reabrir"));

    app.wait_text("main", "dados anteriores voltaram");
    wait_for("both notes again", || {
        (titles(&home) == "Antes do backup,Depois do backup").then_some(())
    });
    let logs = home.logs();
    assert!(
        logs.contains("backup.restore ok") && logs.contains("backup.revert ok"),
        "{logs}"
    );
    assert!(!logs.contains("Antes do backup"), "{logs}");
    app.close();
}

fn approve(google: &FakeGoogle, url: &str) {
    let redirect = google.authorize(url);
    let rest = redirect.trim_start_matches("http://");
    let (authority, path) = rest.split_once('/').expect("redirect");
    let mut stream = TcpStream::connect(authority).expect("connect");
    write!(stream, "GET /{path} HTTP/1.1\r\nHost: {authority}\r\n\r\n").expect("write");
    let _ = stream.read_to_end(&mut Vec::new());
}

#[test]
fn google_pela_tela_conectar_enviar_e_desconectar() {
    let _serial = serial();
    let home = Home::new();
    let google = FakeGoogle::start();
    let browser = home.path().join("navegador.txt");
    let mut command = home.command();
    command.env("BRAIN_TEST_GOOGLE_PORT", google.port().to_string());
    command.env("BRAIN_TEST_BROWSER", &browser);
    let mut app = App::spawn(&home, command);
    app.wait("document.activeElement?.tagName === 'INPUT'");
    study_with_note(&mut app, "Regressão");
    open_backup(&mut app);

    fill(&mut app, "client-id", "cliente-ficticio.apps.googleusercontent.com");
    fill(&mut app, "client-secret", "segredo-ficticio-123");
    app.screenshot("10-cliente-oauth");
    press(&mut app, "Salvar cliente");
    app.wait_text("#google-status", "desconectado");
    app.wait(
        "!document.documentElement.outerHTML.includes('segredo-ficticio-123') && \
              [...document.querySelectorAll('input')].every(i => i.value !== 'segredo-ficticio-123')",
    );

    press(&mut app, "Conectar ao Google");
    app.wait_text("#backup-working", "aprovação no navegador");
    app.screenshot("11-aguardando-aprovacao");
    let url = wait_for("the browser", || {
        fs::read_to_string(&browser).ok().filter(|url| !url.is_empty())
    });
    approve(&google, &url);
    app.wait_text("#google-status", "conectado");
    press(&mut app, "Enviar backup agora");
    app.wait_text("#backup-report", "Backup concluído em");
    press(&mut app, "Ver backups do Drive");
    app.wait("document.querySelector('.list button') !== null");
    app.screenshot("12-conectado");

    google.fail_revocation(503);
    press(&mut app, "Desconectar");
    app.wait_text("#backup-report", "não confirmou a revogação");
    app.wait_text("#google-status", "desconectado");
    app.screenshot("13-desconectado-sem-revogacao");
    let logs = home.logs();
    assert!(
        !logs.contains("segredo-ficticio-123") && logs.contains("google.disconnect not_revoked"),
        "{logs}"
    );
    app.close();
}
