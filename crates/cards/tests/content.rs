#![cfg(test)]

mod common;

use cards::{CardContent, CardError, Face, Rating, UnitId};
use common::{World, ok};
use time::Duration;

fn cloze(text: &str) -> CardContent {
    CardContent::Cloze { text: text.to_owned() }
}

#[test]
fn lacunas_numeradas_sao_revisadas_em_separado() {
    let content = cloze("{{c2::Paris::cidade}} fica na {{c1::França}}; {{c2::Lyon}} também");

    assert_eq!(content.validate(), Ok(()));
    assert_eq!(content.faces(), [Face::Cloze(1), Face::Cloze(2)]);
    let first = content.prompt(Face::Cloze(1)).expect("c1");
    assert_eq!(first.question, "Paris fica na [...]; Lyon também");
    assert_eq!(first.answer, "Paris fica na França; Lyon também");
    let second = content.prompt(Face::Cloze(2)).expect("c2");
    assert_eq!(second.question, "[cidade] fica na França; [...] também");
    assert_eq!(content.prompt(Face::Cloze(3)), None);
    assert_eq!(content.prompt(Face::Forward), None);
}

#[test]
fn chaves_de_latex_dentro_da_lacuna_nao_a_encerram() {
    let content = cloze(r"a {{c1::$x^{y^{2}}$}} e \frac{{a}}{b}");

    let prompt = content.prompt(Face::Cloze(1)).expect("c1");

    assert_eq!(prompt.question, r"a [...] e \frac{{a}}{b}");
    assert_eq!(prompt.answer, r"a $x^{y^{2}}$ e \frac{{a}}{b}");
}

#[test]
fn cards_vazios_ou_com_lacuna_mal_formada_sao_recusados() {
    let basic = |front: &str, back: &str| CardContent::Basic {
        front: front.to_owned(),
        back: back.to_owned(),
    };
    let reversible = CardContent::Reversible {
        front: "a".to_owned(),
        back: "\n".to_owned(),
    };
    assert_eq!(basic(" ", "b").validate(), Err(CardError::EmptyFront));
    assert_eq!(basic("a", "").validate(), Err(CardError::EmptyBack));
    assert_eq!(reversible.validate(), Err(CardError::EmptyBack));
    assert_eq!(cloze("sem lacuna").validate(), Err(CardError::NoCloze));
    for text in [
        "{{c1::aberta",
        "{{c1::}}",
        "{{c1:: ::dica}}",
        "{{c0::zero}}",
        "{{c99999::grande}}",
        "{{c1:um}}",
        "{{c1::fora {{c2::dentro}}}}",
    ] {
        assert_eq!(cloze(text).validate(), Err(CardError::InvalidCloze), "{text}");
    }
}

#[test]
fn erros_e_debug_nao_mostram_o_texto_do_card() {
    let world = World::new();
    let study = world.spaces.study("ML");
    let card = world.basic(study, "SEGREDO");
    let shown = ok(world.cards().present(study, common::unit(&card)));
    let secret = cloze("{{c1::SEGREDO");

    let printed = format!(
        "{card:?} {shown:?} {secret:?} {:?} {}",
        secret.validate(),
        secret.validate().expect_err("invalid")
    );

    assert!(!printed.contains("SEGREDO") && !printed.contains("verso"), "{printed}");
}

#[test]
fn editar_lacunas_guarda_o_agendamento_de_cada_numero() {
    let world = World::new();
    let study = world.spaces.study("ML");
    let card = ok(world.cards().create(study, cloze("{{c1::a}} {{c2::b}}"), None));
    let face = |number| UnitId {
        card: card.id,
        face: Face::Cloze(number),
    };
    world.answer(study, face(2), Rating::Easy);
    let scheduled = ok(world.cards().state(study, face(2)));

    let edited = ok(world
        .cards()
        .edit(study, card.id, card.revision, cloze("{{c1::a}} {{c3::c}}")));

    assert_eq!(world.queued(study), [face(1), face(3)]);
    assert_eq!(
        world.cards().present(study, face(2)).map(|_| ()),
        Err(CardError::CardNotFound)
    );
    assert_eq!(ok(world.cards().history_of(study, face(2))).len(), 1);

    ok(world
        .cards()
        .edit(study, card.id, edited.revision, cloze("{{c2::outra}}")));
    assert_eq!(ok(world.cards().state(study, face(2))), scheduled);
    world.pass(Duration::days(30));
    assert_eq!(world.queued(study), [face(2)]);
}

#[test]
fn mudar_o_tipo_mantem_a_ida_e_guarda_o_resto() {
    let world = World::new();
    let study = world.spaces.study("ML");
    let card = world.basic(study, "a");
    let forward = common::unit(&card);
    world.answer(study, forward, Rating::Easy);
    let scheduled = ok(world.cards().state(study, forward));
    let reversible = CardContent::Reversible {
        front: "a".to_owned(),
        back: "b".to_owned(),
    };

    let as_reversible = ok(world.cards().edit(study, card.id, card.revision, reversible));
    let reverse = UnitId {
        card: card.id,
        face: Face::Reverse,
    };
    assert_eq!(world.queued(study), [reverse]);
    let as_cloze = ok(world
        .cards()
        .edit(study, card.id, as_reversible.revision, cloze("{{c1::a}}")));
    assert_eq!(world.queued(study).len(), 1);
    assert_eq!(world.queued(study)[0].face, Face::Cloze(1));
    ok(world.cards().edit(study, card.id, as_cloze.revision, card.content));

    assert_eq!(ok(world.cards().state(study, forward)), scheduled);
    assert_eq!(ok(world.cards().history_of(study, forward)).len(), 1);
}

#[test]
fn edicao_com_revisao_velha_e_recusada() {
    let world = World::new();
    let study = world.spaces.study("ML");
    let card = world.basic(study, "a");
    ok(world.cards().edit(study, card.id, 1, card.content.clone()));

    let stale = world.cards().edit(study, card.id, 1, card.content.clone());

    assert_eq!(stale.map(|_| ()), Err(CardError::Conflict));
    let invalid = world.cards().edit(study, card.id, 2, cloze("nada"));
    assert_eq!(invalid.map(|_| ()), Err(CardError::NoCloze));
}
