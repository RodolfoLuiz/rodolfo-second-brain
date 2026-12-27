use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use adapter_fsrs::FsrsScheduler;
use adapter_sqlite::{Database, SqliteDatabaseCheck, SqliteSnapshots};
use adapter_system::{FolderStore, FsBlobStore, SystemClock, UuidV7Generator};
use app::{CardStudies, Layout, SpacesReach};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use cards::{CardContent, Cards, Ports, Rating, UnitId, next_rollover};
use kernel::{CardId, Clock, IdGenerator, SpaceId};
use serde_json::{Value, json};
use spaces::{SpaceKind, Spaces};
use testkit::FakeClock;
use time::{OffsetDateTime, UtcOffset};

use crate::harness::{App, Home, serial, wait_for};

const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==";

pub struct Seed {
    layout: Layout,
    database: Database,
    clock: Arc<FakeClock>,
    ids: Arc<dyn IdGenerator>,
}

impl Seed {
    pub fn days_ago(home: &Home, days: i64) -> Self {
        let layout = Layout::new(home.path().to_owned());
        let database = Database::open(&layout.data.database()).expect("database");
        let start = OffsetDateTime::now_utc() - time::Duration::days(days);
        let clock = Arc::new(FakeClock::new(start, UtcOffset::UTC));
        let ids = Arc::new(UuidV7Generator::new(clock.clone() as Arc<dyn Clock>));
        Self {
            layout,
            database,
            clock,
            ids,
        }
    }

    pub fn pass(&self, by: time::Duration) {
        self.clock.advance(by);
    }

    pub fn models(&self) -> adapter_sqlite::SqliteModels {
        self.database.models()
    }

    pub fn study(&self, name: &str) -> SpaceId {
        let repository = self.database.spaces();
        let spaces = Spaces::new(&repository, self.ids.as_ref());
        spaces.create(SpaceKind::Study, name).expect("study").id
    }

    pub fn cards<T>(&self, work: impl FnOnce(Cards<'_>) -> T) -> T {
        let (repository, spaces) = (self.database.cards(), self.database.spaces());
        let studies = CardStudies(Spaces::new(&spaces, self.ids.as_ref()));
        work(Cards::new(Ports {
            repository: &repository,
            studies: &studies,
            scheduler: &FsrsScheduler,
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        }))
    }

    pub fn change_body(&self, note: kernel::NoteId, body: &str) {
        let (repository, spaces) = (self.database.notes(), self.database.spaces());
        let reach = SpacesReach(Spaces::new(&spaces, self.ids.as_ref()));
        let blobs = FsBlobStore::new(self.layout.data.blobs());
        let notes = notes::Notes::new(notes::Ports {
            repository: &repository,
            reach: &reach,
            blobs: &blobs,
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        });
        let revision = notes.open(note).expect("note").revision;
        let edit = notes::NoteEdit {
            body: Some(body),
            ..notes::NoteEdit::default()
        };
        notes.save(note, revision, edit).expect("saved");
    }

    pub fn trash_note_titled(&self, title: &str) {
        let (repository, spaces) = (self.database.notes(), self.database.spaces());
        let reach = SpacesReach(Spaces::new(&spaces, self.ids.as_ref()));
        let blobs = FsBlobStore::new(self.layout.data.blobs());
        let notes = notes::Notes::new(notes::Ports {
            repository: &repository,
            reach: &reach,
            blobs: &blobs,
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        });
        let found = self.database.spaces();
        let spaces = Spaces::new(&found, self.ids.as_ref()).list().expect("spaces");
        let id = spaces
            .iter()
            .flat_map(|space| notes.list(space.id).expect("notes"))
            .find(|note| note.title.as_str() == title)
            .expect("note")
            .id;
        notes.trash(id).expect("trash");
    }

    // A copy of the data taken now, then put back over a root that lost every stored file.
    pub fn backup_lose_files_and_restore(self, folder: &Path) {
        let data = &self.layout.data;
        let ids = UuidV7Generator::new(Arc::new(SystemClock));
        let done = {
            let snapshots = SqliteSnapshots::new(data.database(), data.scratch());
            let ports = backup::Ports {
                source: &snapshots,
                blobs: &FsBlobStore::new(data.blobs()),
                store: &FolderStore::new(folder.to_owned()),
                log: &self.database.backup_log(),
                clock: &SystemClock,
                ids: &ids,
            };
            backup::Backups::new(ports, "0.1.0").run(&|| false).expect("backup")
        };
        std::fs::remove_dir_all(data.blobs()).expect("lose the files");
        // The restore refuses to swap data somebody still has open.
        drop(self.database);
        let store = FolderStore::new(folder.to_owned());
        let restorer = backup::Restorer {
            store: &store,
            area: data,
            database: &SqliteDatabaseCheck,
            ids: &ids,
        };
        restorer.prepare(done.id).expect("prepare").apply().expect("restore");
    }

    pub fn propose(&self, space: SpaceId, front: &str, source_title: &str) {
        let (inbox, origins, spaces) = (self.database.drafts(), self.database.origins(), self.database.spaces());
        let studies = CardStudies(Spaces::new(&spaces, self.ids.as_ref()));
        let id: kernel::NoteId = self.note_id(source_title);
        let proposal = cards::Proposal {
            content: CardContent::Basic {
                front: front.to_owned(),
                back: "resposta".to_owned(),
            },
            source: Some(kernel::SourceRef::note(id)),
        };
        let ports = cards::ProposalPorts {
            inbox: &inbox,
            studies: &studies,
            origins: &origins,
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
            meaning: None,
        };
        let done = cards::Proposals::new(ports)
            .submit(space, cards::Generation::Tool, vec![proposal])
            .expect("proposal");
        assert_eq!(done.accepted.len(), 1, "{done:?}");
    }

    fn note_id(&self, title: &str) -> kernel::NoteId {
        let repository = self.database.spaces();
        let spaces = Spaces::new(&repository, self.ids.as_ref()).list().expect("spaces");
        let notes = self.database.notes();
        spaces
            .iter()
            .flat_map(|space| notes::NoteRepository::in_space(&notes, space.id).expect("notes"))
            .find(|note| note.title.as_str() == title)
            .expect("note")
            .id
    }

    pub fn basic(&self, space: SpaceId, front: &str, back: &str) -> CardId {
        let content = CardContent::Basic {
            front: front.to_owned(),
            back: back.to_owned(),
        };
        self.cards(|cards| cards.create(space, content, None)).expect("card").id
    }

    pub fn answer(&self, space: SpaceId, card: CardId, rating: Rating) {
        self.cards(|cards| {
            let found = cards.card(space, card).expect("card");
            let unit: UnitId = found.units().next().expect("unit");
            let shown = cards.present(space, unit).expect("present");
            cards.answer(&shown, rating, Duration::from_secs(4)).expect("answer");
        });
    }

    pub fn note(&self, space: SpaceId, title: &str, body: &str) -> kernel::NoteId {
        let (repository, spaces) = (self.database.notes(), self.database.spaces());
        let reach = SpacesReach(Spaces::new(&spaces, self.ids.as_ref()));
        let blobs = FsBlobStore::new(self.layout.data.blobs());
        let notes = notes::Notes::new(notes::Ports {
            repository: &repository,
            reach: &reach,
            blobs: &blobs,
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        });
        let draft = notes::NoteDraft { title, body, tags: &[] };
        notes.create(space, draft).expect("note").id
    }

    pub fn consented(&self) {
        let settings = adapter_sqlite::SqliteSettings::new(self.database.clone());
        kernel::SettingStore::set(&settings, "llm.consent.claude-code", "granted").expect("consent");
    }

    pub fn llm(&self, task: sync::TaskKind, config: sync::TaskConfig) {
        let settings = adapter_sqlite::SqliteSettings::new(self.database.clone());
        sync::LlmConfig::new(&settings).set(task, config).expect("llm config");
    }

    pub fn space_named(&self, name: &str) -> SpaceId {
        let repository = self.database.spaces();
        let spaces = Spaces::new(&repository, self.ids.as_ref());
        let found = spaces.list().expect("spaces");
        found
            .iter()
            .find(|space| space.name.as_str() == name)
            .expect("space")
            .id
    }

    pub fn note_in(&self, study: &str, title: &str, body: &str) {
        self.note(self.space_named(study), title, body);
    }

    pub fn image_note(&self, space: SpaceId, padding: u8) -> String {
        let (repository, spaces) = (self.database.notes(), self.database.spaces());
        let reach = SpacesReach(Spaces::new(&spaces, self.ids.as_ref()));
        let blobs = FsBlobStore::new(self.layout.data.blobs());
        let notes = notes::Notes::new(notes::Ports {
            repository: &repository,
            reach: &reach,
            blobs: &blobs,
            clock: self.clock.as_ref(),
            ids: self.ids.as_ref(),
        });
        let draft = notes::NoteDraft {
            title: "Figura",
            body: "",
            tags: &[],
        };
        let note = notes.create(space, draft).expect("note");
        let mut bytes = BASE64_STANDARD.decode(PIXEL).expect("png");
        bytes.extend(std::iter::repeat_n(0, padding.into()));
        let attachment = notes.attach_image(note.id, "p.png", &bytes).expect("attach");
        attachment.sha256.to_string()
    }
}

pub fn count(home: &Home, sql: &str) -> i64 {
    home.sql().query_row(sql, [], |row| row.get(0)).expect("count")
}

pub fn wait_focus(app: &mut App, id: &str) {
    app.wait(&format!("document.activeElement?.id === '{id}'"));
}

fn wait_card(app: &mut App, part: &str) {
    let script = format!(
        "(document.getElementById('card')?.innerText ?? '').includes({})",
        json!(part)
    );
    app.wait_frame(&script);
}

fn focused(app: &mut App) {
    app.page
        .call("Emulation.setFocusEmulationEnabled", json!({ "enabled": true }));
}

fn start_review(app: &mut App, study: &str) {
    app.control('3');
    app.wait_text("h1", "Revisão");
    app.tab_to(&format!("Revisar {study}"));
    app.enter();
    wait_focus(app, "reveal");
}

fn reveal(app: &mut App) {
    wait_focus(app, "reveal");
    app.enter();
    wait_focus(app, "rate-good");
}

fn rate(app: &mut App, key: char) {
    let code = format!("Digit{key}");
    app.key(&key.to_string(), &code, u32::from(key), &key.to_string());
}

fn days_shown(app: &mut App, selector: &str) -> i64 {
    let text = app.text(selector);
    let number = text.split_whitespace().next().expect("interval");
    i64::from_str(number).unwrap_or_else(|_| panic!("not in days: {text}"))
}

fn choose(app: &mut App, id: &str, value: &str) {
    app.page.eval(&format!(
        "{{ const s = document.getElementById('{id}'); s.value = '{value}'; \
         s.dispatchEvent(new Event('change', {{ bubbles: true }})) }}"
    ));
}

#[test]
fn criar_editar_suspender_e_excluir_cards_pelo_teclado() {
    let _serial = serial();
    let home = Home::new();
    let mut app = App::ready(&home);
    app.create_space("ML");
    app.open_space("ML");
    app.tab_to("Cards (0)");
    app.enter();
    wait_focus(&mut app, "card-front");
    app.type_text("Capital da França?");
    app.tab();
    wait_focus(&mut app, "card-back");
    app.type_text("Paris");
    app.control_enter();
    app.wait_text("#card-list", "Capital da França?");

    wait_focus(&mut app, "card-front");
    choose(&mut app, "card-kind", "reversible");
    app.type_text("chien");
    app.tab();
    app.type_text("cachorro");
    app.control_enter();
    app.wait_text("#card-list", "chien");

    choose(&mut app, "card-kind", "cloze");
    app.wait("document.getElementById('card-text') !== null");
    app.tab_to("Texto com lacunas");
    app.type_text("Sem lacuna");
    app.control_enter();
    app.wait_text("[role=alert]", "lacuna");
    app.page.eval("document.getElementById('card-text').select()");
    app.type_text("O gradiente aponta a {{c1::subida}} mais {{c2::íngreme}}.");
    app.control_enter();
    app.wait_text("#card-list", "O gradiente aponta");
    app.screenshot("01-cards");
    assert_eq!(count(&home, "SELECT count(*) FROM card"), 3);
    app.wait_text("#review", "Revisar (5)");

    app.tab_to("Editar card: Capital da França?");
    app.enter();
    wait_focus(&mut app, "card-front");
    app.page.eval("document.getElementById('card-front').select()");
    app.type_text("Capital da Itália?");
    app.tab();
    app.page.eval("document.getElementById('card-back').select()");
    app.type_text("Roma");
    app.screenshot("02-editar-card");
    app.control_enter();
    app.wait_text("#card-list", "Capital da Itália?");
    let edited = "SELECT back FROM card WHERE front = 'Capital da Itália?'";
    assert_eq!(home.text(edited).as_deref(), Some("Roma"));

    app.tab_to("Suspender card: chien");
    app.enter();
    app.wait_text("#card-list", "suspenso");
    app.wait_text("#review", "Revisar (3)");

    app.tab_to("Excluir card: Capital da Itália?");
    app.enter();
    wait_focus(&mut app, "confirm-delete");
    app.screenshot("03-excluir-card");
    assert_eq!(
        count(&home, "SELECT count(*) FROM card WHERE deleted_at IS NOT NULL"),
        0
    );
    app.enter();
    app.wait("!document.getElementById('card-list').innerText.includes('Itália')");
    assert_eq!(
        count(&home, "SELECT count(*) FROM card WHERE deleted_at IS NOT NULL"),
        1
    );

    app.escape();
    app.wait("document.activeElement?.id === 'new-note'");
    app.close();
}

#[test]
fn responder_um_card() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let ml = seed.study("ML");
        seed.basic(ml, "Quanto é $1+1$? <img src=x onerror=alert(1)>", "São **dois**.");
    }
    let mut app = App::ready(&home);
    focused(&mut app);
    start_review(&mut app, "ML");
    wait_card(&mut app, "<img src=x");
    app.wait_frame("document.querySelector('#card math') !== null");
    assert_eq!(app.frame().eval("document.querySelector('#card img')"), Value::Null);
    assert_eq!(
        app.page.eval("document.querySelector('main img, main math')"),
        Value::Null
    );
    assert_eq!(
        app.frame()
            .eval("document.getElementById('card').innerText.includes('dois')"),
        json!(false)
    );
    app.screenshot("10-pergunta");
    thread::sleep(Duration::from_millis(200));
    reveal(&mut app);
    wait_card(&mut app, "dois");
    for (button, name) in [
        ("again", "Errei"),
        ("hard", "Difícil"),
        ("good", "Bom"),
        ("easy", "Fácil"),
    ] {
        app.wait_text(&format!("#rate-{button}"), name);
        assert!(!app.text(&format!("#rate-{button} .interval")).is_empty(), "{button}");
    }
    let shown = days_shown(&mut app, "#rate-good .interval");
    app.screenshot("11-resposta");
    rate(&mut app, '3');
    app.wait_text("#session-done", "Nada mais para revisar");
    app.screenshot("12-fim");

    let answer = "FROM review_log WHERE kind = 'answer' AND rating = 'good'";
    assert_eq!(count(&home, "SELECT count(*) FROM review_log"), 1);
    assert_eq!(count(&home, &format!("SELECT interval_days {answer}")), shown);
    assert_eq!(count(&home, "SELECT interval_days FROM card_state"), shown);
    assert_eq!(
        count(
            &home,
            "SELECT due_day - (SELECT study_day FROM review_log) FROM card_state"
        ),
        shown
    );
    assert!(count(&home, &format!("SELECT response_ms {answer}")) >= 200);
    app.close();
}

fn until_rollover() -> i64 {
    let now = SystemClock.now_utc();
    (next_rollover(&SystemClock, now) - now).whole_seconds()
}

// The real study day must not turn in the middle of a session.
fn clear_of_the_rollover() {
    let left = until_rollover();
    if left < 120 {
        thread::sleep(Duration::from_secs(left.unsigned_abs() + 2));
    }
}

#[test]
fn sessao_de_revisao_pelo_teclado() {
    let _serial = serial();
    clear_of_the_rollover();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let french = seed.study("Francês");
        seed.basic(french, "Primeira pergunta", "Primeira resposta");
        thread::sleep(Duration::from_millis(5));
        seed.clock.advance(time::Duration::seconds(1));
        let content = CardContent::Reversible {
            front: "chien".to_owned(),
            back: "cachorro".to_owned(),
        };
        seed.cards(|cards| cards.create(french, content, None)).expect("card");
    }
    let mut app = App::ready(&home);
    app.open_space("Francês");
    app.wait_text("#review", "Revisar (3)");
    app.tab_to("Revisar (3)");
    app.enter();
    wait_focus(&mut app, "reveal");
    app.wait_text("#progress", "Faltam 3");
    wait_card(&mut app, "Primeira pergunta");

    app.key(" ", "Space", 32, " ");
    wait_focus(&mut app, "rate-good");
    wait_card(&mut app, "Primeira resposta");
    rate(&mut app, '4');
    app.wait_text("#progress", "Faltam 2");
    wait_card(&mut app, "chien");

    reveal(&mut app);
    rate(&mut app, '1');
    app.wait_text("#progress", "Falta 1");
    wait_card(&mut app, "cachorro");

    reveal(&mut app);
    let left = until_rollover();
    app.enter();
    app.wait_text("#session-waiting", "volta em ");
    let step = count(&home, "SELECT step_seconds FROM review_log WHERE rating = 'again'");
    // Ten minutes, unless the study day ends first.
    let expected = left.min(600);
    assert!(
        (expected - 60..=expected).contains(&step) && (step == 600 || left < 660),
        "{step} de {left}"
    );
    let minutes = (step - 1) / 60 + 1;
    let shown = app.text("#session-waiting");
    assert!(
        [minutes, minutes - 1]
            .iter()
            .any(|one| shown.contains(&format!("volta em {one} min"))),
        "{shown} com passo de {step} s"
    );
    app.screenshot("13-passo");

    app.key("u", "KeyU", 85, "u");
    app.wait_text("#progress", "Falta 1");
    app.wait_text("[role=status]", "desfeita");
    wait_card(&mut app, "cachorro");
    reveal(&mut app);
    rate(&mut app, '2');
    app.wait_text("#session-waiting", "volta em");

    assert_eq!(count(&home, "SELECT count(*) FROM review_log WHERE kind = 'answer'"), 4);
    assert_eq!(count(&home, "SELECT count(*) FROM review_log WHERE kind = 'undo'"), 1);

    app.escape();
    app.wait("document.activeElement?.id === 'new-note'");
    app.wait("document.querySelector('iframe').hidden === true");
    app.close();
}

#[test]
fn o_tempo_em_segundo_plano_nao_conta_na_resposta() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let ml = seed.study("ML");
        seed.basic(ml, "Pergunta", "Resposta");
    }
    let mut app = App::ready(&home);
    focused(&mut app);
    start_review(&mut app, "ML");
    app.page.eval("document.hasFocus = () => false");
    thread::sleep(Duration::from_secs(3));
    app.page.eval("delete document.hasFocus");
    thread::sleep(Duration::from_millis(600));
    reveal(&mut app);
    rate(&mut app, '3');
    app.wait_text("#session-done", "Nada mais para revisar");
    let took = count(&home, "SELECT response_ms FROM review_log");
    assert!((300..2500).contains(&took), "{took}");
    app.close();
}

#[test]
fn retencao_acima_do_limite() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        seed.study("Francês");
    }
    let mut app = App::ready(&home);
    app.open_space("Francês");
    app.tab_to("Estatísticas");
    app.enter();
    wait_focus(&mut app, "retention");
    app.wait("document.getElementById('retention').value === '90'");
    for typed in ["97", "99,5"] {
        app.page.eval("document.getElementById('retention').select()");
        app.type_text(typed);
        app.enter();
        app.wait_text("[role=alert]", "97% ou mais é recusada");
        app.wait_text("[role=alert]", "carga de revisão ficaria excessiva");
        assert_eq!(count(&home, "SELECT count(*) FROM study_option"), 0, "{typed}");
        app.wait_text("#desired", "90%");
    }
    app.screenshot("20-retencao-recusada");
    app.page.eval("document.getElementById('retention').select()");
    app.type_text("95");
    app.enter();
    app.wait_text("#desired", "95%");
    let saved = "SELECT CAST(round(retention * 100) AS INTEGER) FROM study_option";
    assert_eq!(count(&home, saved), 95);
    app.close();
}

#[test]
fn comparar_retencao() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 60);
        let french = seed.study("Francês");
        let other = seed.study("ML");
        let cards: Vec<CardId> = (0..4)
            .map(|number| seed.basic(french, &format!("mot {number}"), "palavra"))
            .collect();
        let outside = seed.basic(other, "gradiente", "derivada");
        for card in &cards {
            seed.answer(french, *card, Rating::Good);
        }
        seed.answer(other, outside, Rating::Good);
        seed.clock.advance(time::Duration::days(40));
        for (card, rating) in cards
            .iter()
            .zip([Rating::Good, Rating::Hard, Rating::Easy, Rating::Again])
        {
            seed.answer(french, *card, rating);
        }
        seed.answer(other, outside, Rating::Again);
    }
    let mut app = App::ready(&home);
    app.open_space("Francês");
    app.tab_to("Estatísticas");
    app.enter();
    app.wait_text("h1", "Estatísticas de Francês");
    app.wait_text("#observed", "75% (3 de 4 revisões)");
    app.wait_text("#desired", "90%");
    app.wait_text("#load", "Hoje");
    app.screenshot("21-estatisticas");
    app.close();
}

#[test]
fn imagem_e_formula_no_card_passam_pela_moldura() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let bio = seed.study("Biologia");
        let other = seed.study("ML");
        let own = seed.image_note(bio, 0);
        let foreign = seed.image_note(other, 1);
        let front = format!(
            "Que figura? ![própria](attachment:{own}) ![alheia](attachment:{foreign})\n\n```python\nprint(1)\n```"
        );
        seed.basic(bio, &front, "Um pixel");
    }
    let mut app = App::ready(&home);
    start_review(&mut app, "Biologia");
    app.wait_frame(
        "[...document.querySelectorAll('#card img')].map(i => i.complete && i.naturalWidth).join() === '1,0'",
    );
    app.wait_frame("document.querySelector('#card pre code') !== null");
    assert_eq!(
        app.page.eval("document.querySelector('main img, main pre')"),
        Value::Null
    );
    app.screenshot("14-imagem-e-codigo");
    app.close();
}

pub fn assert_fits(app: &mut App, what: &str) {
    let fits = app.page.eval(
        "[...document.querySelectorAll('main, .page, .review-head, .review-foot, .row, ul.list li')]\
         .every(e => e.scrollWidth <= e.clientWidth + 1) && \
         [...document.querySelectorAll('.review-foot button, .review-head button')]\
         .every(e => { const r = e.getBoundingClientRect(); return r.right <= innerWidth && r.bottom <= innerHeight; })",
    );
    assert_eq!(fits, json!(true), "{what}");
}

#[test]
fn as_telas_de_cards_cabem_na_janela_minima() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let study = seed.study("Probabilidade e inferência estatística para aprendizado de máquina");
        let long = "Por que a estimativa de máxima verossimilhança da variância de uma normal é enviesada ".repeat(3);
        seed.basic(study, &long, "Divide por n em vez de n-1.");
    }
    let mut app = App::ready(&home);
    app.page.call(
        "Emulation.setDeviceMetricsOverride",
        json!({ "width": 720, "height": 480, "deviceScaleFactor": 1, "mobile": false }),
    );
    let name = "Probabilidade e inferência estatística para aprendizado de máquina";
    app.open_space(name);
    assert_fits(&mut app, "study");
    app.screenshot("30-estudo-minima");
    app.tab_to("Cards (1)");
    app.enter();
    wait_focus(&mut app, "card-front");
    assert_fits(&mut app, "cards");
    app.screenshot("31-cards-minima");
    start_review(&mut app, name);
    assert_fits(&mut app, "question");
    reveal(&mut app);
    assert_fits(&mut app, "answer");
    app.screenshot("32-resposta-minima");
    app.close();
}

#[test]
fn revisar_todos_os_estudos_ativos_com_o_foco_dentro_do_card() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 0);
        let french = seed.study("Francês");
        seed.basic(french, "chien", "cachorro");
        seed.clock.advance(time::Duration::seconds(1));
        let ml = seed.study("ML");
        seed.basic(ml, "gradiente", "derivada");
    }
    let mut app = App::ready(&home);
    app.control('3');
    app.wait_text("h1", "Revisão");
    app.wait_text("#due", "1 para hoje");
    app.screenshot("15-modulo-revisao");
    app.tab_to("Revisar todos os estudos (2)");
    app.enter();
    wait_focus(&mut app, "reveal");
    app.wait_text(".review-head h1", "Francês");
    wait_card(&mut app, "chien");

    let middle = "(r => r.left + r.width / 2)(document.querySelector('iframe').getBoundingClientRect())";
    let x = app.page.eval(middle).as_f64().expect("x");
    let y = app
        .page
        .eval(&middle.replace("left + r.width", "top + r.height"))
        .as_f64()
        .expect("y");
    app.click(x, y);
    app.wait("document.activeElement?.id === 'editor-frame'");
    app.key(" ", "Space", 32, " ");
    wait_card(&mut app, "cachorro");
    app.click(x, y);
    app.wait("document.activeElement?.id === 'editor-frame'");
    rate(&mut app, '3');
    app.wait_text(".review-head h1", "ML");
    wait_card(&mut app, "gradiente");

    app.control('1');
    app.wait_text("h1", "Estudos");
    app.wait("document.querySelector('iframe').hidden === true");
    assert_eq!(count(&home, "SELECT count(*) FROM review_log"), 1);
    app.close();
}

#[test]
fn a_imagem_do_card_sobrevive_a_nota_de_origem_excluida_em_definitivo() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 40);
        let biology = seed.study("Biologia");
        let image = seed.image_note(biology, 0);
        seed.basic(
            biology,
            &format!("Que figura? ![figura](attachment:{image})"),
            "Um pixel",
        );
        seed.trash_note_titled("Figura");
    }
    let drawn = "[...document.querySelectorAll('#card img')].map(i => i.complete && i.naturalWidth).join() === '1'";

    let mut app = App::ready(&home);
    wait_for("the purge", || {
        (count(&home, "SELECT count(*) FROM note") == 0).then_some(())
    });
    assert_eq!(count(&home, "SELECT count(*) FROM attachment"), 0);
    start_review(&mut app, "Biologia");
    app.wait_frame(drawn);
    app.screenshot("61-imagem-sem-a-nota");
    app.close();

    let folder = tempfile::tempdir().expect("backups");
    Seed::days_ago(&home, 0).backup_lose_files_and_restore(folder.path());

    let mut app = App::ready(&home);
    start_review(&mut app, "Biologia");
    app.wait_frame(drawn);
    app.close();
}

#[test]
fn a_imagem_do_rascunho_pendente_sobrevive_a_nota_excluida_antes_da_aprovacao() {
    let _serial = serial();
    let home = Home::new();
    {
        let seed = Seed::days_ago(&home, 40);
        let biology = seed.study("Biologia");
        let image = seed.image_note(biology, 0);
        seed.propose(biology, &format!("Que figura? ![figura](attachment:{image})"), "Figura");
        seed.trash_note_titled("Figura");
    }
    let drawn = "[...document.querySelectorAll('#card img')].map(i => i.complete && i.naturalWidth).join() === '1'";
    let open_drafts = |app: &mut App| {
        app.control('1');
        app.open_space("Biologia");
        app.tab_to("Rascunhos (1)");
        app.enter();
        app.wait("document.activeElement?.classList.contains('approve')");
    };

    let mut app = App::ready(&home);
    wait_for("the purge", || {
        (count(&home, "SELECT count(*) FROM note") == 0).then_some(())
    });
    open_drafts(&mut app);
    app.wait_frame(drawn);
    app.close();

    let folder = tempfile::tempdir().expect("backups");
    Seed::days_ago(&home, 0).backup_lose_files_and_restore(folder.path());

    let mut app = App::ready(&home);
    open_drafts(&mut app);
    app.wait_frame(drawn);
    app.enter();
    app.wait_text("#draft-count", "Aguardando aprovação: 0");
    start_review(&mut app, "Biologia");
    app.wait_frame(drawn);
    app.close();
}
