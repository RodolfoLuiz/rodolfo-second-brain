#![cfg(test)]

mod common;

use cards::{CardContent, CardError, Face, Rating, Scope, StudyDay, StudyState, UnitId};
use common::{BRT, World, ok, unit, units};
use kernel::Clock;
use time::macros::{date, datetime, offset};
use time::{Duration, UtcOffset};

#[test]
fn criar_card_a_mao() {
    let world = World::new();
    let french = world.spaces.study("Francês");

    let card = world.basic(french, "pergunta");

    assert_eq!(card.space, french);
    assert_eq!(card.source, None);
    assert_eq!(
        world.queued(french),
        [UnitId {
            card: card.id,
            face: Face::Forward
        }]
    );
    assert_eq!(ok(world.cards().state(french, unit(&card))), None);
    assert_eq!(ok(world.cards().card(french, card.id)), card);
}

#[test]
fn card_reversivel() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let content = CardContent::Reversible {
        front: "chien".to_owned(),
        back: "cachorro".to_owned(),
    };
    let card = ok(world.cards().create(french, content, None));
    let [forward, reverse] = [Face::Forward, Face::Reverse].map(|face| UnitId { card: card.id, face });
    assert_eq!(world.queued(french), [forward, reverse]);
    let question = |face| ok(world.cards().present(french, face)).prompt().question.clone();
    assert_eq!(question(forward), "chien");
    assert_eq!(question(reverse), "cachorro");

    world.answer(french, forward, Rating::Easy);
    world.answer(french, reverse, Rating::Again);
    let first = ok(world.cards().state(french, forward)).expect("forward");
    let second = ok(world.cards().state(french, reverse)).expect("reverse");

    assert_ne!(first.due, second.due);
    assert_ne!(first.memory, second.memory);
    world.pass(Duration::minutes(10));
    assert_eq!(world.queued(french), [reverse]);
}

#[test]
fn limite_de_cards_novos() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let ml = world.spaces.study("ML");
    world.limit(french, 10);
    let french_cards: Vec<UnitId> = (0..25)
        .map(|index| unit(&world.basic(french, &format!("p{index}"))))
        .collect();
    let other = unit(&world.basic(ml, "ml"));

    assert_eq!(world.queued(french), french_cards[..10]);
    let everything = units(&ok(world.cards().queue(Scope::AllStudies)).items);
    assert_eq!(everything.len(), 11);
    assert!(everything.contains(&other));

    for unit in &french_cards[..3] {
        world.answer(french, *unit, Rating::Easy);
    }
    assert_eq!(world.queued(french), french_cards[3..10]);

    world.pass(Duration::days(1));
    assert_eq!(world.queued(french), french_cards[3..13]);
}

#[test]
fn card_suspenso() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let card = world.basic(french, "a");
    let other = world.basic(french, "b");

    let suspended = ok(world.cards().set_suspended(french, card.id, card.revision, true));

    assert_eq!(world.queued(french), [unit(&other)]);
    assert_eq!(
        world.cards().present(french, unit(&card)).map(|_| ()),
        Err(CardError::Suspended)
    );
    ok(world.cards().set_suspended(french, card.id, suspended.revision, false));
    assert_eq!(world.queued(french), [unit(&card), unit(&other)]);
}

#[test]
fn card_excluido_sai_da_fila_e_da_lista() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let card = world.basic(french, "a");

    ok(world.cards().delete(french, card.id, card.revision));

    assert_eq!(world.queued(french), []);
    assert_eq!(ok(world.cards().list(french)), []);
    let gone = world.cards().card(french, card.id).map(|_| ());
    assert_eq!(gone, Err(CardError::CardNotFound));
}

#[test]
fn so_estudos_ativos_tem_cards_e_filas() {
    let world = World::new();
    let ml = world.spaces.study("ML");
    let stats = world.spaces.study("Estatística");
    let project = world.spaces.project("brain");
    world.spaces.link(ml, stats);
    let mine = world.basic(ml, "a");
    let theirs = world.basic(stats, "b");
    let content = mine.content.clone();

    assert_eq!(
        world.cards().create(project, content.clone(), None),
        Err(CardError::NotAStudy)
    );
    assert_eq!(world.queued(ml), [unit(&mine)]);
    assert_eq!(
        world.cards().card(ml, theirs.id).map(|_| ()),
        Err(CardError::CardNotFound)
    );
    assert_eq!(
        world.cards().present(ml, unit(&theirs)).map(|_| ()),
        Err(CardError::CardNotFound)
    );

    world.spaces.archive(ml);

    let everything = units(&ok(world.cards().queue(Scope::AllStudies)).items);
    assert_eq!(everything, [unit(&theirs)]);
    let archived = Err(CardError::SpaceArchived);
    assert_eq!(world.cards().queue(Scope::Study(ml)).map(|_| ()), archived);
    assert_eq!(world.cards().create(ml, content, None).map(|_| ()), archived);
    assert_eq!(world.cards().present(ml, unit(&mine)).map(|_| ()), archived);
    world.spaces.reactivate(ml);
    assert_eq!(world.queued(ml), [unit(&mine)]);
    assert_eq!(cards::Studies::state(&world.spaces, ml), Ok(StudyState::ActiveStudy));
}

#[test]
fn a_fila_traz_passos_vencidos_revisoes_por_dia_e_novos_por_criacao() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let [late, early, step_late, step_early, fresh] =
        ["a", "b", "c", "d", "e"].map(|front| unit(&world.basic(french, front)));
    world.answer(french, early, Rating::Good);
    world.pass(Duration::days(1));
    world.answer(french, late, Rating::Good);
    world.pass(Duration::days(30));
    world.answer(french, step_early, Rating::Again);
    world.pass(Duration::minutes(1));
    world.answer(french, step_late, Rating::Again);
    world.pass(Duration::minutes(10));

    let queue = world.queued(french);

    assert_eq!(queue, [step_early, step_late, early, late, fresh]);
    assert_eq!(world.queued(french), queue);
}

#[test]
fn passo_volta_a_fila_so_quando_vence() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let card = unit(&world.basic(french, "a"));
    world.answer(french, card, Rating::Again);
    let due = world.clock.now_utc() + Duration::minutes(10);

    let waiting = world.queue(french);
    assert_eq!(waiting.items, []);
    assert_eq!(waiting.next_step_at, Some(due));

    world.pass(Duration::minutes(10) - Duration::seconds(1));
    assert_eq!(world.queued(french), []);
    world.pass(Duration::seconds(1));
    assert_eq!(world.queued(french), [card]);
    assert_eq!(world.queue(french).next_step_at, None);
}

#[test]
fn o_dia_de_estudo_vira_as_quatro_horas_locais() {
    let before = StudyDay::at(datetime!(2026-03-10 03:59:59.999 -3), BRT);
    let after = StudyDay::at(datetime!(2026-03-10 04:00 -3), BRT);

    assert_eq!(before.date(), date!(2026 - 03 - 09));
    assert_eq!(after.date(), date!(2026 - 03 - 10));
    let same_instant = datetime!(2026-03-10 06:30 UTC);
    assert_eq!(StudyDay::at(same_instant, BRT).date(), date!(2026 - 03 - 09));
    assert_eq!(StudyDay::at(same_instant, offset!(+1)).date(), date!(2026 - 03 - 10));
}

#[test]
fn a_revisao_aparece_na_virada_do_dia() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let card = unit(&world.basic(french, "a"));
    world.answer(french, card, Rating::Good);
    let due = ok(world.cards().state(french, card)).expect("state").due;
    let cards::Due::Day(day) = due else {
        panic!("a review is due on a day");
    };
    let rollover = day.date().midnight().assume_offset(BRT) + Duration::hours(4);
    world.pass(rollover - world.clock.now_utc() - Duration::seconds(1));
    assert_eq!(world.queued(french), []);

    world.pass(Duration::seconds(1));

    assert_eq!(world.queued(french), [card]);
}

#[test]
fn mudar_o_fuso_nao_recalcula_o_dia_gravado() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    world.limit(french, 1);
    let first = unit(&world.basic(french, "a"));
    let second = unit(&world.basic(french, "b"));
    let answered = world.answer(french, first, Rating::Easy);
    assert_eq!(answered.study_day.date(), date!(2026 - 03 - 10));
    assert_eq!(world.queued(french), []);

    world.clock.set_offset(offset!(+9));
    assert_eq!(world.queued(french), []);
    world.pass(Duration::hours(12));
    assert_eq!(world.queued(french), [second]);

    world.clock.set_offset(offset!(-10));
    assert_eq!(world.queued(french), []);
    let history = ok(world.cards().history_of(french, first));
    assert_eq!(history, [answered]);
}

#[derive(Debug)]
struct Daylight {
    now: std::sync::Mutex<time::OffsetDateTime>,
}

impl Clock for Daylight {
    fn now_utc(&self) -> time::OffsetDateTime {
        *self.now.lock().expect("clock")
    }

    fn local_offset(&self, at: time::OffsetDateTime) -> UtcOffset {
        let starts = datetime!(2026-03-08 07:00 UTC);
        let ends = datetime!(2026-11-01 06:00 UTC);
        if at >= starts && at < ends {
            offset!(-4)
        } else {
            offset!(-5)
        }
    }
}

#[test]
fn horario_de_verao_usa_o_fuso_de_cada_instante() {
    let clock = Daylight {
        now: std::sync::Mutex::new(datetime!(2026-03-07 12:00 -5)),
    };
    let day = |instant| StudyDay::of(&clock, instant).date();

    assert_eq!(day(datetime!(2026-03-07 03:30 -5)), date!(2026 - 03 - 06));
    assert_eq!(day(datetime!(2026-03-08 04:00 -4)), date!(2026 - 03 - 08));
    assert_eq!(day(datetime!(2026-03-08 03:59 -4)), date!(2026 - 03 - 07));
    assert_eq!(day(datetime!(2026-11-01 04:00 -5)), date!(2026 - 11 - 01));
    assert_eq!(day(datetime!(2026-11-01 03:59 -5)), date!(2026 - 10 - 31));
    assert_eq!(
        cards::next_rollover(&clock, datetime!(2026-03-07 12:00 -5)),
        datetime!(2026-03-08 04:00 -4)
    );
    assert_eq!(
        cards::next_rollover(&clock, datetime!(2026-10-31 12:00 -4)),
        datetime!(2026-11-01 04:00 -5)
    );
    assert_eq!(
        cards::next_rollover(&clock, datetime!(2026-03-10 02:00 -4)),
        datetime!(2026-03-10 04:00 -4)
    );
}

#[test]
fn card_alterado_entre_mostrar_e_responder_nao_gera_registro() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let card = world.basic(french, "a");
    let shown = ok(world.cards().present(french, unit(&card)));
    ok(world.cards().set_suspended(french, card.id, card.revision, true));

    let answered = world.cards().answer(&shown, Rating::Good, std::time::Duration::ZERO);

    assert_eq!(answered.map(|_| ()), Err(CardError::Conflict));
    assert_eq!(ok(world.cards().history_of(french, unit(&card))), []);
}

#[test]
fn a_fila_de_todos_os_estudos_mistura_pela_mesma_ordem() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let ml = world.spaces.study("ML");
    let review = unit(&world.basic(ml, "a"));
    world.answer(ml, review, Rating::Good);
    let first = unit(&world.basic(ml, "b"));
    world.pass(Duration::days(30));
    let second = unit(&world.basic(french, "c"));
    let step = unit(&world.basic(french, "d"));
    world.answer(french, step, Rating::Again);
    world.pass(Duration::minutes(10));

    let everything = units(&ok(world.cards().queue(Scope::AllStudies)).items);

    assert_eq!(everything, [step, review, first, second]);
}
