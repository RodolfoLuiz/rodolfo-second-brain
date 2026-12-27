use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;

use serde_json::json;
use testkit::FakeGoogle;
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime};

use crate::backup::{fill, open_backup};
use crate::cards::Seed;
use crate::harness::{App, Home, serial, wait_for};
use crate::search::{ask, open_search, written};

const AULAS: &str = "aulas@group.calendar.google.invalid";

struct Agenda {
    google: FakeGoogle,
    app: App,
    home: Home,
}

// Hours from now, as the calendar writes them.
fn hours(from_now: i64) -> String {
    let at = OffsetDateTime::now_utc() + Duration::hours(from_now);
    let at = at.replace_nanosecond(0).expect("whole seconds");
    at.format(&Rfc3339).expect("date")
}

impl Agenda {
    fn new() -> Self {
        Self::over(|_| {})
    }

    // `prepare` fills the data before the app opens them.
    fn over(prepare: impl FnOnce(&Home)) -> Self {
        let google = FakeGoogle::start();
        google.add_calendar(AULAS, "Aulas");
        google.add_calendar("pessoal@exemplo.invalid", "Pessoal");
        google.put_event(AULAS, "ml_1", "ML T1", &hours(2), &hours(3));
        google.put_event(AULAS, "ml_2", "ML T2", &hours(170), &hours(171));
        google.put_event(AULAS, "dentista", "Dentista", &hours(5), &hours(6));
        let home = Home::new();
        prepare(&home);
        let mut command = home.command();
        command.env("BRAIN_TEST_GOOGLE_PORT", google.port().to_string());
        command.env("BRAIN_TEST_BROWSER", home.path().join("navegador.txt"));
        let mut app = App::spawn(&home, command);
        app.wait("document.activeElement?.tagName === 'INPUT'");
        Self { google, home, app }
    }

    fn study(&mut self, name: &str) {
        self.app.control('1');
        self.app.wait("document.activeElement?.id === 'new-space'");
        self.app.create_space(name);
    }

    fn save_client(&mut self) {
        open_backup(&mut self.app);
        fill(
            &mut self.app,
            "client-id",
            "cliente-ficticio.apps.googleusercontent.com",
        );
        fill(&mut self.app, "client-secret", "segredo-ficticio-123");
        press(&mut self.app, "Salvar cliente");
        self.app.wait_text("#google-status", "desconectado");
    }

    fn open_calendar(&mut self) {
        self.app.control('5');
        self.app.wait("document.getElementById('open-calendar') !== null");
        self.app.tab_to("Agenda do Google");
        self.app.enter();
        self.app.wait_text("h1", "Agenda do Google");
    }

    fn approve(&mut self) {
        let browser = self.home.path().join("navegador.txt");
        let url = wait_for("the browser", || {
            fs::read_to_string(&browser).ok().filter(|url| !url.is_empty())
        });
        fs::remove_file(&browser).expect("browser file");
        let redirect = self.google.authorize(&url);
        let rest = redirect.trim_start_matches("http://");
        let (authority, path) = rest.split_once('/').expect("redirect");
        let mut stream = TcpStream::connect(authority).expect("connect");
        write!(stream, "GET /{path} HTTP/1.1\r\nHost: {authority}\r\n\r\n").expect("write");
        let _ = stream.read_to_end(&mut Vec::new());
    }

    // Connects, chooses the calendar of the classes and waits for them.
    fn connected(&mut self) {
        self.save_client();
        self.open_calendar();
        press(&mut self.app, "Conectar ao Google");
        self.approve();
        self.app.wait_text("#calendars", "Aulas");
        press(&mut self.app, "Aulas");
        self.app.wait_text("#calendar-updated", "Última leitura");
    }

    fn open_classes(&mut self, study: &str) {
        self.app.control('1');
        self.app.wait("document.activeElement?.id === 'new-space'");
        self.app.open_space(study);
        self.app.wait("document.getElementById('classes') !== null");
        self.open_classes_here();
    }

    fn open_classes_here(&mut self) {
        let label = self.app.text("#classes");
        self.app.tab_to(label.trim());
        self.app.enter();
        self.app.wait_text("h1", "Aulas de");
    }

    fn add_rule(&mut self, prefix: &str) {
        fill(&mut self.app, "new-rule", prefix);
        press(&mut self.app, "Adicionar regra");
        self.app.wait_text("#rules", &format!("“{prefix}”"));
    }

    // A study with its rule and the classes already read.
    fn with_classes() -> Self {
        let mut agenda = Self::new();
        agenda.study("ML");
        agenda.connected();
        agenda.open_classes("ML");
        agenda.add_rule("ML");
        agenda.app.wait_text("#class-list", "ML T1");
        agenda
    }

    // Writes down the first class of the list and comes back to it.
    fn take_note(&mut self) {
        press(&mut self.app, "Anotar ML T1");
        self.app.wait("document.getElementById('note-title') !== null");
        self.app.wait_editor();
        self.app.escape();
        self.app.wait("document.getElementById('classes') !== null");
        self.open_classes_here();
    }

    fn update(&mut self) {
        press(&mut self.app, "Atualizar agora");
    }

    fn notes(&self) -> String {
        let all = "SELECT group_concat(title, ',') FROM (SELECT title FROM note ORDER BY title)";
        self.home.text(all).unwrap_or_default()
    }
}

// Reached with Tab and pressed from the keyboard, as a person without a mouse would.
fn press(app: &mut App, label: &str) {
    let find = format!(
        "[...document.querySelectorAll('button, input[type=checkbox]')].find(b => !b.disabled && \
         (b.getAttribute('aria-label') || b.innerText || '').trim() === {})",
        json!(label)
    );
    app.wait(&format!("{find} !== undefined"));
    app.tab_to(label);
    if app.page.eval("document.activeElement.type === 'checkbox'") == json!(true) {
        app.key(" ", "Space", 32, " ");
    } else {
        app.enter();
    }
}

#[test]
fn conectar() {
    let _serial = serial();
    let mut agenda = Agenda::new();
    agenda.save_client();
    agenda.open_calendar();
    agenda.app.wait_text("#calendar-status", "desconectado");
    agenda.app.screenshot("80-desconectada");

    agenda.app.tab_to("Conectar ao Google");
    agenda.app.enter();
    agenda.approve();

    agenda.app.wait_text("#calendar-status", "conectado");
    agenda.app.wait_text("#calendars", "Aulas");
    agenda.app.wait_text("#calendars", "Pessoal");
    press(&mut agenda.app, "Aulas");
    agenda.app.wait_text("#calendar-updated", "Última leitura");
    agenda.app.screenshot("81-agendas");
    agenda.app.close();
}

#[test]
fn autorizacao_negada() {
    let _serial = serial();
    let mut agenda = Agenda::new();
    agenda.save_client();
    agenda.open_calendar();
    agenda.google.deny_consent();

    press(&mut agenda.app, "Conectar ao Google");
    agenda.approve();

    agenda.app.wait_text("#calendar-report", "negada");
    agenda.app.wait_text("#calendar-report", "conectar");
    agenda.app.wait_text("#calendar-status", "desconectado");
    agenda.app.screenshot("82-negada");
    agenda.app.close();
}

#[test]
fn desconectar() {
    let _serial = serial();
    let mut agenda = Agenda::with_classes();
    agenda.take_note();
    agenda.open_calendar();

    press(&mut agenda.app, "Desconectar");

    agenda.app.wait_text("#calendar-status", "desconectado");
    agenda.open_classes("ML");
    agenda.app.wait_text("#class-list", "ML T1");
    agenda.app.wait_text("#class-list", "Abrir nota");
    assert!(agenda.notes().starts_with("ML T1 ("), "{}", agenda.notes());
    agenda.app.close();
}

#[test]
fn regra_por_titulo() {
    let _serial = serial();
    let mut agenda = Agenda::with_classes();

    agenda.app.wait_text("#class-list", "ML T2");
    agenda.app.wait_text("#rules", "2 aulas");
    assert!(!agenda.app.text("main").contains("Dentista"));
    agenda.app.screenshot("83-aulas");
    agenda.app.close();
}

#[test]
fn evento_em_dois_estudos() {
    let _serial = serial();
    let mut agenda = Agenda::new();
    agenda.study("ML");
    agenda.study("Revisão");
    agenda.connected();
    agenda.open_classes("ML");
    agenda.add_rule("ML");
    agenda.open_classes("Revisão");
    agenda.add_rule("ML T1");

    agenda.app.wait_text("#class-list", "mais de um estudo");
    agenda.app.screenshot("84-conflito");
    press(&mut agenda.app, "Usar em ML para ML T1");

    agenda
        .app
        .wait("!document.querySelector('#class-list').innerText.includes('ML T1')");
    agenda.open_classes("ML");
    agenda.app.wait_text("#class-list", "ML T1");
    assert!(!agenda.app.text("#class-list").contains("mais de um estudo"));
    agenda.app.close();
}

#[test]
fn criar_nota_da_aula_de_hoje() {
    let _serial = serial();
    let mut agenda = Agenda::with_classes();

    press(&mut agenda.app, "Anotar ML T1");

    agenda
        .app
        .wait("document.getElementById('note-title')?.value.startsWith('ML T1 (') === true");
    agenda.app.wait_editor();
    agenda.app.close();
}

#[test]
fn aula_com_nota() {
    let _serial = serial();
    let mut agenda = Agenda::with_classes();
    agenda.take_note();
    let written = agenda.notes();

    press(&mut agenda.app, "Abrir nota de ML T1");

    agenda
        .app
        .wait("document.getElementById('note-title')?.value.startsWith('ML T1 (') === true");
    assert_eq!(agenda.notes(), written);
    agenda.app.close();
}

#[test]
fn a_note_shows_the_class_it_was_written_for() {
    let _serial = serial();
    let mut agenda = Agenda::with_classes();
    agenda.take_note();
    press(&mut agenda.app, "Abrir nota de ML T1");
    agenda.app.wait("document.getElementById('note-title') !== null");
    agenda.app.wait_editor();

    agenda.app.tab_to("Relações");
    agenda.app.enter();

    agenda.app.wait_text("#related", "Aula");
    agenda.app.wait_text("#related", "ML T1 · ");
    agenda.app.wait_text("#related", "aula anotada nesta nota");
    agenda.app.screenshot("89-relacoes-aula");
    let label = agenda.app.text("#related button.name");
    agenda.app.tab_to(label.trim());
    agenda.app.enter();
    agenda.app.wait_text("h1", "Aulas de ML");
    agenda.app.close();
}

#[test]
fn aula_remarcada() {
    let _serial = serial();
    let mut agenda = Agenda::with_classes();
    agenda.take_note();
    let before = agenda.app.text("#class-list");
    agenda.google.put_event(AULAS, "ml_1", "ML T1", &hours(50), &hours(51));

    agenda.update();

    agenda.app.wait(&format!(
        "document.querySelector('#class-list').innerText !== {}",
        json!(before)
    ));
    agenda.app.wait_text("#class-list", "Abrir nota");
    press(&mut agenda.app, "Abrir nota de ML T1");
    agenda.app.wait("document.getElementById('note-title') !== null");
    assert_eq!(agenda.notes().matches("ML T1").count(), 1);
    agenda.app.close();
}

#[test]
fn aula_excluida() {
    let _serial = serial();
    let mut agenda = Agenda::with_classes();
    agenda.take_note();
    agenda.google.cancel_event(AULAS, "ml_1");

    agenda.update();

    agenda.app.wait_text("#class-list", "removida da agenda");
    agenda.app.screenshot("85-removida");
    press(&mut agenda.app, "Abrir nota de ML T1");
    agenda
        .app
        .wait("document.getElementById('note-title')?.value.startsWith('ML T1 (') === true");
    agenda.app.close();
}

#[test]
fn autorizacao_expirada() {
    let _serial = serial();
    let mut agenda = Agenda::with_classes();
    agenda.take_note();
    agenda.google.revoke_all();

    agenda.update();

    agenda.app.wait_text("#class-connection", "expirou");
    agenda.app.wait_text("#class-connection", "Reconectar");
    agenda.app.wait_text("#class-list", "ML T1");
    agenda.app.screenshot("86-expirada");
    press(&mut agenda.app, "Abrir nota de ML T1");
    agenda.app.wait("document.getElementById('note-title') !== null");
    agenda.app.close();
}

#[test]
fn sem_rede() {
    let _serial = serial();
    let mut agenda = Agenda::with_classes();
    agenda.take_note();
    agenda.google.drop_calendar(usize::MAX);

    agenda.update();

    agenda.app.wait_text("#calendar-report", "agenda agora");
    agenda.app.wait_text("#class-list", "ML T2");
    agenda.app.screenshot("88-sem-rede");
    press(&mut agenda.app, "Abrir nota de ML T1");
    agenda.app.wait("document.getElementById('note-title') !== null");
    agenda.app.escape();
    agenda.app.wait("document.getElementById('classes') !== null");
    agenda.google.drop_calendar(0);
    agenda.open_classes_here();
    agenda.update();
    agenda.app.wait("document.getElementById('calendar-report') === null");
    agenda.app.close();
}

#[test]
fn a_reading_can_be_cancelled() {
    let _serial = serial();
    let mut agenda = Agenda::with_classes();
    agenda.google.drop_calendar(usize::MAX);
    agenda.update();

    press(&mut agenda.app, "Cancelar");

    agenda.app.wait_text("#calendar-report", "Leitura da agenda cancelada.");
    agenda.app.wait_text("#class-list", "ML T1");
    agenda.app.screenshot("90-cancelada");
    agenda.app.close();
}

// Nothing answers on the network from here on: everything of the person's keeps working.
#[test]
fn sem_internet() {
    let _serial = serial();
    let mut agenda = Agenda::over(|home| {
        let seed = Seed::days_ago(home, 0);
        let ml = seed.study("ML");
        written(home, &seed, ml, "Gradiente", "O quasar desce o gradiente.");
        seed.basic(ml, "Pergunta sem rede", "Resposta sem rede");
    });
    agenda.connected();
    agenda.open_classes("ML");
    agenda.add_rule("ML");
    agenda.app.wait_text("#class-list", "ML T1");
    agenda.google.drop_calendar(usize::MAX);

    agenda.app.control('1');
    agenda.app.wait("document.activeElement?.id === 'new-space'");
    agenda.app.open_space("ML");
    agenda.app.open_note("Gradiente");
    agenda.app.escape();
    agenda.app.wait("document.activeElement?.id === 'new-note'");
    agenda.app.create_note("Escrita sem rede");
    agenda.app.back_to_space();
    agenda.app.wait_text("#notes", "Escrita sem rede");

    press(&mut agenda.app, "Revisar (1)");
    agenda.app.wait("document.activeElement?.id === 'reveal'");
    agenda.app.key(" ", "Space", 32, " ");
    agenda.app.wait("document.activeElement?.id === 'rate-good'");
    agenda.app.key("3", "Digit3", 51, "3");
    agenda
        .app
        .wait("document.querySelector('.rate') === null && document.getElementById('rate-good') === null");

    open_search(&mut agenda.app);
    ask(&mut agenda.app, "quasar");
    agenda.app.wait_text("#search-results", "O quasar desce o gradiente.");

    agenda.open_classes("ML");
    agenda.update();
    agenda.app.wait_text("#calendar-report", "agenda agora");
    agenda.app.wait_text("#class-list", "ML T1");
    agenda.app.screenshot("91-sem-internet");
    agenda.app.close();
}

#[test]
fn abrir_um_estudo() {
    let _serial = serial();
    let mut agenda = Agenda::with_classes();
    agenda.take_note();
    agenda.study("Francês");

    agenda.app.open_space("ML");
    agenda.app.wait_text("#classes", "Aulas (2)");
    agenda.app.wait_text("#books", "Livros (0)");
    agenda.app.wait_text("#cards", "Cards (0)");
    agenda.app.wait_text("#notes", "ML T1 (");
    agenda.app.screenshot("87-estudo");
    agenda.app.control('1');
    agenda.app.wait("document.activeElement?.id === 'new-space'");
    agenda.app.open_space("Francês");

    agenda.app.wait_text("#classes", "Aulas (0)");
    assert!(!agenda.app.text("main").contains("ML T1"));
    agenda.app.close();
}
