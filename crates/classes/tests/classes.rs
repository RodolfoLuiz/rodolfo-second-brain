#![cfg(test)]

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use classes::{
    Assignment, CalendarError, ClassError, ClassNotes, ClassStudies, ClassView, Classes, Delta, Lookup, NoteState,
    Occurrence, Ports, StudyState,
};
use kernel::{IdGenerator, NoteId, SpaceId};
use testkit::{FakeCalendar, FakeClock, InMemoryClasses, SequentialIds, contract};
use time::macros::{datetime, offset};
use time::{Duration, OffsetDateTime};

#[derive(Default)]
struct Studies(Mutex<BTreeMap<SpaceId, StudyState>>);

impl ClassStudies for Studies {
    fn state(&self, space: SpaceId) -> Result<StudyState, Lookup> {
        let states = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(states.get(&space).copied().unwrap_or(StudyState::Missing))
    }
}

#[derive(Default)]
struct Notebook {
    notes: Mutex<BTreeMap<NoteId, (SpaceId, String, NoteState)>>,
    // Creations still to fail, after or before the note is written.
    failing: Mutex<Vec<bool>>,
}

impl Notebook {
    fn set(&self, note: NoteId, state: NoteState) {
        self.notes.lock().expect("notes").get_mut(&note).expect("note").2 = state;
    }

    fn get(&self, note: NoteId) -> (SpaceId, String) {
        let (study, title, _) = self.notes.lock().expect("notes")[&note].clone();
        (study, title)
    }

    fn count(&self) -> usize {
        self.notes.lock().expect("notes").len()
    }
}

impl ClassNotes for Notebook {
    fn create(&self, id: NoteId, study: SpaceId, title: &str) -> Result<(), Lookup> {
        let failure = self.failing.lock().expect("failing").pop();
        if failure == Some(false) {
            return Err(Lookup::Notes);
        }
        let mut notes = self.notes.lock().expect("notes");
        assert!(!notes.contains_key(&id), "a note is created once");
        notes.insert(id, (study, title.to_owned(), NoteState::Live));
        match failure {
            Some(true) => Err(Lookup::Notes),
            _ => Ok(()),
        }
    }

    fn state(&self, note: NoteId) -> Result<NoteState, Lookup> {
        let notes = self.notes.lock().expect("notes");
        Ok(notes.get(&note).map_or(NoteState::Gone, |found| found.2))
    }
}

struct World {
    repository: InMemoryClasses,
    studies: Studies,
    notes: Notebook,
    calendar: FakeCalendar,
    clock: FakeClock,
    ids: SequentialIds,
}

fn occurrence(event: &str, title: &str, start: OffsetDateTime) -> Occurrence {
    Occurrence {
        event: event.to_owned(),
        title: title.to_owned(),
        start,
        end: start + Duration::hours(1),
        all_day: false,
    }
}

const MONDAY: OffsetDateTime = datetime!(2026-03-09 13:00 UTC);

impl World {
    fn new() -> Self {
        let world = Self {
            repository: InMemoryClasses::default(),
            studies: Studies::default(),
            notes: Notebook::default(),
            calendar: FakeCalendar::default(),
            clock: FakeClock::new(datetime!(2026-03-10 12:00 UTC), offset!(-3)),
            ids: SequentialIds::default(),
        };
        world.classes().select_calendars(&["aulas"]).expect("calendars");
        world
    }

    fn classes(&self) -> Classes<'_> {
        Classes::new(Ports {
            repository: &self.repository,
            studies: &self.studies,
            notes: &self.notes,
            clock: &self.clock,
            ids: &self.ids,
        })
    }

    fn study(&self, prefix: &str) -> SpaceId {
        let id = SpaceId::from(self.ids.next_id());
        self.set(id, StudyState::Active);
        self.classes().add_rule(id, prefix).expect("rule");
        id
    }

    fn set(&self, study: SpaceId, state: StudyState) {
        self.studies.0.lock().expect("studies").insert(study, state);
    }

    fn sync(&self, changed: Vec<Occurrence>, removed: &[&str]) {
        self.calendar.answer(Ok(Delta {
            changed,
            removed: removed.iter().map(|one| (*one).to_owned()).collect(),
            cursor: Some("seguinte".to_owned()),
        }));
        self.classes().refresh(&self.calendar).expect("refresh");
    }

    fn list(&self, study: SpaceId) -> Vec<ClassView> {
        self.classes().list(study).expect("list")
    }

    fn titles(&self, study: SpaceId) -> Vec<String> {
        self.list(study).into_iter().map(|view| view.event.title).collect()
    }
}

#[test]
fn a_regra_por_titulo_traz_so_as_aulas_que_comecam_com_ela() {
    let world = World::new();
    let ml = world.study("ML");
    world.sync(
        vec![
            occurrence("b", "ml T2", MONDAY + Duration::days(7)),
            occurrence("a", "ML T1", MONDAY),
            occurrence("c", "Dentista", MONDAY),
            occurrence("d", "Revisão de ML", MONDAY),
        ],
        &[],
    );

    assert_eq!(world.titles(ml), ["ML T1", "ml T2"]);
    assert_eq!(world.list(ml)[0].assignment, Assignment::Study(ml));
    world.classes().remove_rule(ml, "ML").expect("remove");
    assert_eq!(world.titles(ml), Vec::<String>::new());
}

#[test]
fn titulo_que_comeca_com_emoji() {
    let rule = |prefix: &str| classes::ClassRule {
        study: "01920000-0000-7000-8000-000000000001".parse().expect("id"),
        prefix: prefix.to_owned(),
    };
    for title in ["💼 ML · G2 — Redes", "❤️ ML", "  (ML) revisão", "🇫🇷 ml", "ML T1"] {
        assert!(rule("ML").matches(title), "{title}");
    }
    for title in ["💼 Aula de ML", "🏋️ Academia", "💼", ""] {
        assert!(!rule("ML").matches(title), "{title}");
    }
    assert!(rule("💼 ML").matches("💼 ML · G2"));
    assert!(!rule("💼 ML").matches("❤️ ML"));
    assert!(rule("🔁").matches("🔁 Francês"));
    assert!(!rule("🔁").matches("🇫🇷 Francês"));
}

#[test]
fn regras_vazias_repetidas_ou_fora_de_um_estudo_ativo_sao_recusadas() {
    let world = World::new();
    let ml = world.study("ML");
    let classes = world.classes();
    assert_eq!(classes.add_rule(ml, "  "), Err(ClassError::EmptyRule));
    assert_eq!(classes.add_rule(ml, " ml "), Err(ClassError::RepeatedRule));
    let missing = SpaceId::from(world.ids.next_id());
    assert_eq!(classes.add_rule(missing, "X"), Err(ClassError::StudyNotFound));
    world.set(missing, StudyState::NotStudy);
    assert_eq!(classes.add_rule(missing, "X"), Err(ClassError::NotAStudy));
    world.set(ml, StudyState::Archived);
    assert_eq!(classes.add_rule(ml, "X"), Err(ClassError::Archived));
    let prefixes: Vec<String> = classes
        .rules(ml)
        .expect("rules")
        .into_iter()
        .map(|rule| rule.prefix)
        .collect();
    assert_eq!(prefixes, ["ML"]);
}

#[test]
fn a_aula_de_dois_estudos_espera_a_escolha() {
    let world = World::new();
    let ml = world.study("ML");
    let seminar = world.study("ML Sem");
    world.sync(vec![occurrence("a", "ML Seminário", MONDAY)], &[]);
    let class = world.list(ml)[0].event.id;
    let both = vec![ml, seminar];
    assert_eq!(world.list(ml)[0].assignment, Assignment::Conflict(both.clone()));
    assert_eq!(world.list(seminar)[0].assignment, Assignment::Conflict(both.clone()));
    assert_eq!(world.classes().open_note(class), Err(ClassError::ChooseStudy(both)));
    assert_eq!(world.notes.count(), 0);

    world.classes().choose(class, seminar).expect("choose");

    assert_eq!(world.list(seminar)[0].assignment, Assignment::Study(seminar));
    assert_eq!(world.list(ml), []);
    let stranger = world.study("Outro");
    assert_eq!(world.classes().choose(class, stranger), Err(ClassError::Unmatched));
}

#[test]
fn um_estudo_arquivado_nao_disputa_aulas() {
    let world = World::new();
    let ml = world.study("ML");
    let old = world.study("ML");
    world.set(old, StudyState::Archived);
    world.sync(vec![occurrence("a", "ML T1", MONDAY)], &[]);
    assert_eq!(world.list(ml)[0].assignment, Assignment::Study(ml));
}

#[test]
fn a_nota_da_aula_leva_titulo_e_data_e_e_reaberta() {
    let world = World::new();
    let ml = world.study("ML");
    let late = datetime!(2026-03-10 01:30 UTC);
    let holiday = Occurrence {
        all_day: true,
        ..occurrence("dia", "ML [prova] | final\n", datetime!(2026-03-12 00:00 UTC))
    };
    world.sync(
        vec![
            occurrence("a", "ML T1", late),
            holiday,
            occurrence("x", &format!("ML {}", "a".repeat(400)), MONDAY),
        ],
        &[],
    );
    let classes = world.list(ml);
    let by = |event: &str| {
        classes
            .iter()
            .find(|view| view.event.key.event == event)
            .expect(event)
            .event
            .id
    };

    let note = world.classes().open_note(by("a")).expect("note");

    assert_eq!(
        world.notes.get(note),
        (ml, "ML T1 (09/03/2026)".to_owned()),
        "the date is the local one"
    );
    assert_eq!(world.classes().open_note(by("a")), Ok(note));
    let whole_day = world.classes().open_note(by("dia")).expect("note");
    assert_eq!(world.notes.get(whole_day).1, "ML prova final (12/03/2026)");
    let long = world.classes().open_note(by("x")).expect("note");
    assert_eq!(world.notes.get(long).1.chars().count(), 200);
    assert!(world.notes.get(long).1.ends_with(" (09/03/2026)"));
    assert_eq!(world.notes.count(), 3);
}

#[test]
fn a_aula_remarcada_mostra_o_novo_horario_com_a_mesma_nota() {
    let world = World::new();
    let ml = world.study("ML");
    world.sync(vec![occurrence("a", "ML T1", MONDAY)], &[]);
    let class = world.list(ml)[0].event.id;
    let note = world.classes().open_note(class).expect("note");
    world.clock.advance(Duration::days(1));
    let later = MONDAY + Duration::days(2);

    world.sync(vec![occurrence("a", "Aula transferida", later)], &[]);

    let view = world.list(ml).remove(0);
    assert_eq!((view.event.id, view.event.start), (class, later));
    assert_eq!(
        view.event.title, "Aula transferida",
        "the note keeps the class in its study"
    );
    assert_eq!(view.event.note.map(|held| held.note), Some(note));
    assert_eq!(world.classes().open_note(class), Ok(note));
}

#[test]
fn a_aula_excluida_com_nota_fica_marcada_como_removida() {
    let world = World::new();
    let ml = world.study("ML");
    world.sync(
        vec![occurrence("a", "ML T1", MONDAY), occurrence("b", "ML T2", MONDAY)],
        &[],
    );
    let class = world.list(ml)[0].event.id;
    let note = world.classes().open_note(class).expect("note");

    world.sync(Vec::new(), &["a", "b"]);

    let listed = world.list(ml);
    assert_eq!(listed.len(), 1, "the class without a note just goes");
    assert!(listed[0].event.removed);
    assert_eq!(world.notes.state(note), Ok(NoteState::Live));
    assert_eq!(world.classes().open_note(class), Ok(note));
    world.sync(vec![occurrence("a", "ML T1", MONDAY)], &[]);
    assert!(!world.list(ml)[0].event.removed, "restored in the calendar");
}

#[test]
fn a_nota_na_lixeira_nao_e_duplicada_e_a_apagada_pode_ser_refeita() {
    let world = World::new();
    let ml = world.study("ML");
    world.sync(vec![occurrence("a", "ML T1", MONDAY)], &[]);
    let class = world.list(ml)[0].event.id;
    let note = world.classes().open_note(class).expect("note");
    world.notes.set(note, NoteState::Trashed);
    assert_eq!(world.classes().open_note(class), Err(ClassError::NoteTrashed));
    world.notes.set(note, NoteState::Gone);
    let fresh = world.classes().open_note(class).expect("fresh");
    assert_ne!(fresh, note);
}

#[test]
fn falha_na_agenda_mantem_as_aulas_e_as_notas_conhecidas() {
    let world = World::new();
    let ml = world.study("ML");
    world.sync(vec![occurrence("a", "ML T1", MONDAY)], &[]);
    let class = world.list(ml)[0].event.id;
    let note = world.classes().open_note(class).expect("note");
    let before = world.list(ml);
    for failure in [CalendarError::ReconnectRequired, CalendarError::Unavailable] {
        world.calendar.answer(Err(failure));
        let refused = world.classes().refresh(&world.calendar);
        assert_eq!(refused, Err(ClassError::Calendar(failure)));
        assert_eq!(world.list(ml), before);
        assert_eq!(world.classes().open_note(class), Ok(note));
    }
}

#[test]
fn a_leitura_e_incremental_e_recomeca_quando_o_marcador_vence() {
    let world = World::new();
    let ml = world.study("ML");
    let past = datetime!(2026-01-05 13:00 UTC);
    world.sync(
        vec![
            occurrence("velha", "ML antiga", past),
            occurrence("a", "ML T1", MONDAY),
            occurrence("b", "ML T2", MONDAY + Duration::days(7)),
        ],
        &[],
    );
    for view in world.list(ml) {
        world.classes().open_note(view.event.id).expect("note");
    }
    world.calendar.answer(Err(CalendarError::CursorExpired));
    world.sync(vec![occurrence("a", "ML T1", MONDAY)], &[]);

    let asked = world.calendar.asked();
    let cursors: Vec<Option<&str>> = asked.iter().map(|one| one.cursor.as_deref()).collect();
    assert_eq!(cursors, [None, Some("seguinte"), None]);
    let now = datetime!(2026-03-10 12:00 UTC);
    assert_eq!(asked[0].window.from, now - Duration::days(classes::DAYS_BEHIND));
    assert_eq!(asked[0].window.until, now + Duration::days(classes::DAYS_AHEAD));
    let removed: Vec<(String, bool)> = world
        .list(ml)
        .into_iter()
        .map(|view| (view.event.key.event, view.event.removed))
        .collect();
    let expected = [("velha", false), ("a", false), ("b", true)];
    assert_eq!(removed, expected.map(|(event, gone)| (event.to_owned(), gone)));
}

#[test]
fn deixar_de_escolher_uma_agenda_tira_as_aulas_sem_nota() {
    let world = World::new();
    let ml = world.study("ML");
    world.sync(
        vec![
            occurrence("a", "ML T1", MONDAY),
            occurrence("b", "ML T2", MONDAY + Duration::days(1)),
        ],
        &[],
    );
    let class = world.list(ml)[0].event.id;
    world.classes().open_note(class).expect("note");

    world.classes().select_calendars(&[]).expect("none");

    assert_eq!(world.titles(ml), ["ML T1"]);
    assert!(!world.list(ml)[0].event.removed);
    world.classes().refresh(&world.calendar).expect("refresh");
    assert_eq!(world.calendar.asked().len(), 1);
}

#[test]
fn o_repositorio_em_memoria_cumpre_o_contrato() {
    let ids = SequentialIds::default();
    let study = SpaceId::from(ids.next_id());
    let note = NoteId::from(ids.next_id());
    contract::classes::run(&InMemoryClasses::default(), study, note, &ids);
}

#[test]
fn a_janela_avanca_com_o_tempo_e_as_aulas_novas_aparecem() {
    let world = World::new();
    let ml = world.study("ML");
    world.sync(vec![occurrence("a", "ML T1", MONDAY)], &[]);
    let start = datetime!(2026-03-10 12:00 UTC);
    world.clock.advance(Duration::days(29));
    world.sync(Vec::new(), &[]);
    world.clock.advance(Duration::days(2));
    let later = occurrence("b", "ML T15", start + Duration::days(100));

    world.sync(vec![occurrence("a", "ML T1", MONDAY), later.clone()], &[]);
    world.sync(Vec::new(), &[]);
    world.clock.advance(Duration::days(101));
    world.sync(vec![later], &[]);

    let asked = world.calendar.asked();
    let cursors: Vec<bool> = asked.iter().map(|one| one.cursor.is_some()).collect();
    assert_eq!(cursors, [false, true, false, true, false]);
    assert_eq!(asked[2].window.until, start + Duration::days(31 + classes::DAYS_AHEAD));
    assert_eq!(asked[4].window.until, start + Duration::days(132 + classes::DAYS_AHEAD));
    assert!(world.titles(ml).contains(&"ML T15".to_owned()));
}

#[test]
fn a_releitura_completa_confirma_cada_aula_com_nota_antes_de_marcar_como_removida() {
    let world = World::new();
    let ml = world.study("ML");
    let day = |days| MONDAY + Duration::days(days);
    let all = ["movida", "apagada", "incerta", "solta"];
    world.sync(
        all.iter()
            .map(|event| occurrence(event, &format!("ML {event}"), day(1)))
            .collect(),
        &[],
    );
    let noted: Vec<_> = world
        .list(ml)
        .into_iter()
        .filter(|view| view.event.key.event != "solta")
        .collect();
    for view in noted {
        world.classes().open_note(view.event.id).expect("note");
    }
    world
        .calendar
        .knows("movida", Ok(Some(occurrence("movida", "ML movida", day(200)))));
    world.calendar.knows("incerta", Err(CalendarError::Unavailable));
    world.calendar.answer(Err(CalendarError::CursorExpired));

    world.sync(Vec::new(), &[]);

    let mut found: Vec<(String, bool, OffsetDateTime)> = world
        .list(ml)
        .into_iter()
        .map(|view| (view.event.key.event, view.event.removed, view.event.start))
        .collect();
    found.sort();
    let expected = [
        ("apagada", true, day(1)),
        ("incerta", false, day(1)),
        ("movida", false, day(200)),
    ];
    assert_eq!(
        found,
        expected.map(|(event, removed, start)| (event.to_owned(), removed, start))
    );
    let mut asked = world.calendar.looked_up();
    asked.sort();
    assert_eq!(
        asked,
        ["apagada", "incerta", "movida"],
        "only classes with a note are looked up"
    );
}

#[test]
fn a_nova_tentativa_depois_de_uma_falha_nao_cria_outra_nota() {
    for written in [true, false] {
        let world = World::new();
        let ml = world.study("ML");
        world.sync(vec![occurrence("a", "ML T1", MONDAY)], &[]);
        let class = world.list(ml)[0].event.id;
        world.notes.failing.lock().expect("failing").push(written);
        assert_eq!(world.classes().open_note(class), Err(ClassError::Lookup(Lookup::Notes)));
        world.sync(Vec::new(), &["a"]);
        world.sync(vec![occurrence("a", "ML T1", MONDAY)], &[]);
        assert_eq!(
            world.list(ml)[0].event.id,
            class,
            "a class that may have a note is kept"
        );

        let note = world.classes().open_note(class).expect("retried");

        assert_eq!(world.notes.count(), 1, "written: {written}");
        assert_eq!(world.classes().open_note(class), Ok(note));
        assert_eq!(world.list(ml)[0].event.note.map(|held| held.note), Some(note));
    }
}

#[test]
fn a_agenda_que_falha_nao_impede_a_leitura_das_outras() {
    let world = World::new();
    let ml = world.study("ML");
    world
        .classes()
        .select_calendars(&["quebrada", "aulas"])
        .expect("calendars");
    world.calendar.answer(Err(CalendarError::Failed));
    world.calendar.answer(Ok(Delta {
        changed: vec![occurrence("a", "ML T1", MONDAY)],
        removed: Vec::new(),
        cursor: Some("c".to_owned()),
    }));

    assert_eq!(
        world.classes().refresh(&world.calendar),
        Err(ClassError::Calendar(CalendarError::Failed))
    );

    assert_eq!(world.titles(ml), ["ML T1"]);
}

#[test]
fn sem_autorizacao_nenhuma_outra_agenda_e_consultada() {
    let world = World::new();
    world.classes().select_calendars(&["um", "dois"]).expect("calendars");
    world.calendar.answer(Err(CalendarError::ReconnectRequired));

    assert_eq!(
        world.classes().refresh(&world.calendar),
        Err(ClassError::Calendar(CalendarError::ReconnectRequired))
    );
    assert_eq!(world.calendar.asked().len(), 1);
}

#[test]
fn uma_ocorrencia_fora_da_janela_so_vale_para_uma_aula_ja_conhecida() {
    let world = World::new();
    let ml = world.study("ML");
    world.sync(vec![occurrence("a", "ML T1", MONDAY)], &[]);
    let far = MONDAY + Duration::days(200);

    world.sync(vec![occurrence("a", "ML T1", far), occurrence("b", "ML T30", far)], &[]);

    let list = world.list(ml);
    assert_eq!(list.len(), 1, "a new occurrence beyond the window is left for later");
    assert_eq!(list[0].event.start, far);
}

#[test]
fn a_mesma_ocorrencia_repetida_numa_leitura_vale_uma_vez() {
    let world = World::new();
    let ml = world.study("ML");

    world.sync(
        vec![
            occurrence("a", "ML antes", MONDAY),
            occurrence("a", "ML depois", MONDAY),
        ],
        &[],
    );

    assert_eq!(world.titles(ml), ["ML depois"]);
}

#[test]
fn esquecer_os_marcadores_forca_a_leitura_completa() {
    let world = World::new();
    world.sync(Vec::new(), &[]);
    world.classes().forget_cursors().expect("forget");

    world.sync(Vec::new(), &[]);

    let asked = world.calendar.asked();
    assert_eq!(asked[1].cursor, None);
    assert_eq!(world.classes().selected_calendars(), Ok(vec!["aulas".to_owned()]));
}

#[test]
fn a_nota_criada_enquanto_a_agenda_era_lida_nao_se_perde() {
    let world = World::new();
    let ml = world.study("ML");
    world.sync(vec![occurrence("a", "ML T1", MONDAY)], &[]);
    let class = world.list(ml)[0].event.id;
    world.calendar.answer(Ok(Delta {
        changed: vec![occurrence("a", "ML T1 nova sala", MONDAY)],
        removed: Vec::new(),
        cursor: Some("depois".to_owned()),
    }));

    let reading = world.classes().fetch(&world.calendar).expect("fetch");
    assert_eq!(world.titles(ml), ["ML T1"], "reading the calendar writes nothing");
    let note = world.classes().open_note(class).expect("note");
    world.classes().apply(reading).expect("apply");

    let found = &world.list(ml)[0].event;
    assert_eq!(
        (found.title.as_str(), found.note.map(|held| held.note)),
        ("ML T1 nova sala", Some(note))
    );
}

#[test]
fn o_que_foi_lido_de_uma_agenda_que_saiu_da_escolha_e_descartado() {
    let world = World::new();
    let ml = world.study("ML");
    world.calendar.answer(Ok(Delta {
        changed: vec![occurrence("a", "ML T1", MONDAY)],
        removed: Vec::new(),
        cursor: Some("c".to_owned()),
    }));
    let reading = world.classes().fetch(&world.calendar).expect("fetch");
    world.classes().select_calendars(&[]).expect("none");

    world.classes().apply(reading).expect("apply");

    assert!(world.list(ml).is_empty());
}

#[test]
fn cada_regra_mostra_as_aulas_que_pega() {
    let world = World::new();
    let ml = world.study("ML");
    world.classes().add_rule(ml, "Estat").expect("rule");
    let other = world.study("Fran");
    world.sync(
        vec![
            occurrence("b", "ML T2", MONDAY + Duration::days(7)),
            occurrence("a", "ML T1", MONDAY),
            occurrence("c", "Estatística 1", MONDAY),
            occurrence("d", "Francês", MONDAY),
        ],
        &[],
    );

    let caught: Vec<(String, Vec<String>)> = world
        .classes()
        .caught(ml)
        .expect("caught")
        .into_iter()
        .map(|(rule, events)| (rule.prefix, events.into_iter().map(|event| event.title).collect()))
        .collect();

    let expected = [("ML", vec!["ML T1", "ML T2"]), ("Estat", vec!["Estatística 1"])];
    let expected: Vec<(String, Vec<String>)> = expected
        .into_iter()
        .map(|(prefix, titles)| (prefix.to_owned(), titles.into_iter().map(str::to_owned).collect()))
        .collect();
    assert_eq!(caught, expected);
    assert_eq!(world.classes().caught(other).expect("caught")[0].1.len(), 1);
}

#[test]
fn aula_marcada_e_remarcada() {
    let world = World::new();
    let ml = world.study("ML");
    world.sync(vec![occurrence("a", "ML T1", MONDAY)], &[]);
    let class = world.list(ml)[0].event.id;
    world.repository.mark(class, ml);

    let later = MONDAY + Duration::days(2);
    world.sync(vec![occurrence("a", "Aula de revisão", later)], &[]);

    let view = world.list(ml).pop().expect("class");
    assert_eq!((view.event.id, view.event.start), (class, later));
    assert_eq!(view.event.title, "Aula de revisão");
    assert_eq!(view.assignment, Assignment::Study(ml));
    world.classes().remove_rule(ml, "ML").expect("rule");
    assert_eq!(world.list(ml).len(), 1);
    assert_eq!(world.classes().study_of(class), Ok(Some(ml)));
    let note = world.classes().open_note(class).expect("note");
    assert_eq!(world.notes.get(note).0, ml);
}

#[test]
fn aula_marcada_e_excluida() {
    let world = World::new();
    let ml = world.study("ML");
    world.sync(
        vec![occurrence("a", "ML T1", MONDAY), occurrence("b", "ML T2", MONDAY)],
        &[],
    );
    let class = world.list(ml)[0].event.id;
    world.repository.mark(class, ml);

    world.sync(vec![], &["a", "b"]);

    let left = world.list(ml);
    assert_eq!(left.len(), 1);
    assert_eq!((left[0].event.id, left[0].event.removed), (class, true));
    world.classes().select_calendars(&[]).expect("calendars");
    assert_eq!(world.titles(ml), ["ML T1"]);
}

#[test]
fn a_marcacao_feita_enquanto_a_agenda_era_lida_segura_a_aula() {
    let world = World::new();
    let ml = world.study("ML");
    world.sync(vec![occurrence("a", "ML T1", MONDAY)], &[]);
    let class = world.list(ml)[0].event.id;
    world.calendar.answer(Ok(Delta {
        removed: vec!["a".to_owned()],
        ..Delta::default()
    }));
    let read = world.classes().fetch(&world.calendar).expect("fetch");
    world.repository.mark(class, ml);

    world.classes().apply(read).expect("apply");

    assert!(world.list(ml)[0].event.removed);
}

#[test]
fn uma_aula_disputada_ou_desconhecida_nao_tem_estudo() {
    let world = World::new();
    let ml = world.study("ML");
    world.study("ML T");
    world.sync(vec![occurrence("a", "ML T1", MONDAY)], &[]);
    let class = world.list(ml)[0].event.id;
    assert_eq!(world.classes().study_of(class), Ok(None));
    let unknown = kernel::ClassId::from(world.ids.next_id());
    assert_eq!(world.classes().study_of(unknown), Ok(None));
}
