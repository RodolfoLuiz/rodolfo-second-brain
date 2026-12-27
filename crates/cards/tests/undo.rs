#![cfg(test)]

mod common;

use cards::{CardError, Entry, Observed, Rating, Scope};
use common::{World, ok, unit};
use time::Duration;

#[test]
fn desfazer_a_ultima_resposta() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let card = unit(&world.basic(french, "a"));
    world.answer(french, card, Rating::Good);
    world.pass(Duration::days(40));
    let before = ok(world.cards().state(french, card));
    let answered = world.answer(french, card, Rating::Again);
    world.pass(Duration::seconds(20));

    let undone = ok(world.cards().undo(Scope::Study(french)));

    assert_eq!(ok(world.cards().state(french, card)), before);
    assert_eq!(world.queued(french), [card]);
    let history = ok(world.cards().history_of(french, card));
    assert_eq!(history.len(), 3);
    assert_eq!(history[1], answered);
    assert_eq!(history[2], undone);
    assert_eq!(undone.entry, Entry::Undo { answer: answered.id });
    assert_eq!(undone.at, answered.at + Duration::seconds(20));
}

#[test]
fn desfazer_duas_vezes_volta_duas_respostas_e_depois_recusa() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let card = unit(&world.basic(french, "a"));
    let first = world.answer(french, card, Rating::Again);
    let after_first = ok(world.cards().state(french, card));
    world.pass(Duration::minutes(10));
    let second = world.answer(french, card, Rating::Good);
    let scope = Scope::Study(french);

    let one = ok(world.cards().undo(scope));
    assert_eq!(one.entry, Entry::Undo { answer: second.id });
    assert_eq!(ok(world.cards().state(french, card)), after_first);
    let two = ok(world.cards().undo(scope));
    assert_eq!(two.entry, Entry::Undo { answer: first.id });
    assert_eq!(ok(world.cards().state(french, card)), None);
    assert_eq!(world.queued(french), [card]);

    assert_eq!(world.cards().undo(scope), Err(CardError::NothingToUndo));
    assert_eq!(ok(world.cards().history_of(french, card)).len(), 4);
}

#[test]
fn desfazer_depois_de_outra_resposta_atinge_so_a_mais_recente() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let ml = world.spaces.study("ML");
    let [a, b] = ["a", "b"].map(|front| unit(&world.basic(french, front)));
    let c = unit(&world.basic(ml, "c"));
    world.answer(french, a, Rating::Good);
    let kept = ok(world.cards().state(french, a));
    world.answer(french, b, Rating::Good);
    world.answer(ml, c, Rating::Easy);

    assert_eq!(ok(world.cards().undo(Scope::Study(french))).unit, b);
    assert_eq!(ok(world.cards().state(french, a)), kept);
    assert_eq!(ok(world.cards().state(french, b)), None);
    assert!(ok(world.cards().state(ml, c)).is_some());
    assert_eq!(ok(world.cards().undo(Scope::AllStudies)).unit, c);
    assert_eq!(ok(world.cards().undo(Scope::AllStudies)).unit, a);
}

#[test]
fn so_se_desfaz_no_dia_de_estudo_da_resposta() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let card = unit(&world.basic(french, "a"));
    world.answer(french, card, Rating::Good);
    let scheduled = ok(world.cards().state(french, card));
    world.pass(Duration::days(1));

    let refused = world.cards().undo(Scope::Study(french));

    assert_eq!(refused, Err(CardError::UndoTooOld));
    assert_eq!(ok(world.cards().state(french, card)), scheduled);
    assert_eq!(ok(world.cards().history_of(french, card)).len(), 1);
}

#[test]
fn uma_resposta_dada_na_virada_ainda_pode_ser_desfeita_em_seguida() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let card = unit(&world.basic(french, "a"));
    world.pass(Duration::hours(19) - Duration::seconds(1));
    world.answer(french, card, Rating::Good);
    world.pass(Duration::seconds(5));

    ok(world.cards().undo(Scope::Study(french)));

    assert_eq!(ok(world.cards().state(french, card)), None);
}

#[test]
fn desfazer_alcanca_card_excluido_e_recusa_estudo_arquivado() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let card = world.basic(french, "a");
    world.answer(french, unit(&card), Rating::Good);
    world.spaces.archive(french);
    let archived = world.cards().undo(Scope::Study(french));
    assert_eq!(archived, Err(CardError::SpaceArchived));
    assert_eq!(world.cards().undo(Scope::AllStudies), Err(CardError::NothingToUndo));

    world.spaces.reactivate(french);
    ok(world.cards().delete(french, card.id, card.revision));
    ok(world.cards().undo(Scope::Study(french)));

    assert_eq!(ok(world.cards().state(french, unit(&card))), None);
    assert_eq!(world.queued(french), []);
}

#[test]
fn desfeito_o_card_novo_continua_contando_no_limite_do_dia() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    world.limit(french, 2);
    let cards: Vec<_> = ["a", "b", "c", "d"]
        .map(|front| unit(&world.basic(french, front)))
        .to_vec();
    world.answer(french, cards[0], Rating::Easy);
    world.answer(french, cards[1], Rating::Easy);
    assert_eq!(world.queued(french), []);

    ok(world.cards().undo(Scope::Study(french)));
    assert_eq!(world.queued(french), [cards[1]]);
    world.answer(french, cards[1], Rating::Easy);

    assert_eq!(world.queued(french), []);
    world.pass(Duration::days(1));
    assert_eq!(world.queued(french), cards[2..]);
}

#[test]
fn as_estatisticas_ignoram_respostas_desfeitas_e_sao_do_estudo() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let ml = world.spaces.study("ML");
    let [a, b, c] = ["a", "b", "c"].map(|front| unit(&world.basic(french, front)));
    let other = unit(&world.basic(ml, "o"));
    for card in [a, b, c] {
        world.answer(french, card, Rating::Good);
    }
    world.answer(ml, other, Rating::Good);
    assert_eq!(ok(world.cards().stats(french, 1)).observed, None);
    world.pass(Duration::days(100));
    world.answer(french, a, Rating::Good);
    world.answer(french, b, Rating::Again);
    world.answer(ml, other, Rating::Again);
    world.answer(french, c, Rating::Again);
    ok(world.cards().undo(Scope::Study(french)));
    world.pass(Duration::minutes(10));
    world.answer(french, b, Rating::Good);

    let stats = ok(world.cards().stats(french, 1));

    assert_eq!(stats.observed, Some(Observed { recalled: 1, total: 2 }));
    assert_eq!(stats.desired.value(), 0.90);
}

#[test]
fn a_carga_prevista_conta_o_que_esta_marcado_por_dia() {
    let world = World::new();
    let french = world.spaces.study("Francês");
    let [a, b, c, _new] = ["a", "b", "c", "d"].map(|front| unit(&world.basic(french, front)));
    world.answer(french, a, Rating::Good);
    world.answer(french, b, Rating::Easy);
    world.answer(french, c, Rating::Again);
    let today = world.answer(french, common::unit(&world.basic(french, "e")), Rating::Hard);
    let day = today.study_day;

    let load = ok(world.cards().stats(french, 10)).load;

    assert_eq!(load.len(), 10);
    assert_eq!(load[0], (day, 1));
    assert_eq!(load[1], (day.plus(1), 1));
    assert_eq!(load[2], (day.plus(2), 0));
    assert_eq!(load[3], (day.plus(3), 1));
    assert_eq!(load[8], (day.plus(8), 1));
    let total: u32 = load.iter().map(|(_, count)| count).sum();
    assert_eq!(total, 4);
    world.pass(Duration::days(200));
    assert_eq!(ok(world.cards().stats(french, 3)).load[0].1, 4);
}
