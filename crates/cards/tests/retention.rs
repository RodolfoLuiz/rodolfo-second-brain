#![cfg(test)]

mod common;

use cards::{AdviceOutcome, Rating, Retention, RetentionAdvice, StudyOptions, Tuning, TuningPorts};
use common::{World, ok};
use kernel::SpaceId;
use testkit::{FakeScheduler, FakeTrainer, InMemoryModels};
use time::Duration;

struct Lab {
    world: World,
    models: InMemoryModels,
    trainer: FakeTrainer,
}

impl Lab {
    fn new() -> Self {
        Self {
            world: World::new(),
            models: InMemoryModels::default(),
            trainer: FakeTrainer::default(),
        }
    }

    fn studied(&self, name: &str, cards: usize, new_per_day: u32) -> SpaceId {
        let space = self.world.spaces.study(name);
        self.world.limit(space, u32::MAX);
        for number in 0..cards {
            let card = self.world.basic(space, &format!("{name} {number}"));
            let unit = card.units().next().expect("unit");
            let rating = [Rating::Again, Rating::Hard, Rating::Good, Rating::Good, Rating::Easy][number % 5];
            self.world.answer(space, unit, rating);
        }
        self.world.limit(space, new_per_day);
        self.world.pass(Duration::days(1));
        space
    }

    fn advise(&self, space: SpaceId) -> AdviceOutcome {
        let tuning = Tuning::new(TuningPorts {
            cards: &self.world.repository,
            models: &self.models,
            studies: &self.world.spaces,
            scheduler: &FakeScheduler,
            trainer: &self.trainer,
            clock: &self.world.clock,
            ids: &self.world.ids,
        });
        match tuning.suggest_retention(space) {
            Ok(outcome) => outcome,
            Err(error) => panic!("advice: {error}"),
        }
    }

    fn advice(&self, space: SpaceId) -> RetentionAdvice {
        match self.advise(space) {
            AdviceOutcome::Ready(advice) => advice,
            other => panic!("no advice: {other:?}"),
        }
    }
}

fn values(advice: &RetentionAdvice) -> Vec<f64> {
    advice.options.iter().map(|option| option.retention.value()).collect()
}

#[test]
fn tres_valores_com_tempo_diario_e_nada_muda_sem_confirmacao() {
    let lab = Lab::new();
    let french = lab.studied("Francês", 120, 5);
    let before = ok(lab.world.cards().options(french));
    let history = ok(lab.world.cards().list(french));

    let advice = lab.advice(french);

    assert_eq!(advice.current, Retention::DEFAULT);
    assert_eq!(values(&advice), [0.80, 0.85, 0.90, 0.95]);
    assert!(advice.options.iter().all(|option| option.seconds_per_day > 0.0));
    assert_eq!(ok(lab.world.cards().options(french)), before);
    assert_eq!(ok(lab.world.cards().list(french)), history);
}

#[test]
fn o_valor_atual_aparece_mesmo_fora_da_lista_e_a_escolha_e_do_usuario() {
    let lab = Lab::new();
    let french = lab.studied("Francês", 120, 5);
    let chosen = StudyOptions {
        retention: Retention::new(0.87).expect("retention"),
        ..ok(lab.world.cards().options(french))
    };
    ok(lab.world.cards().set_options(french, chosen));

    let advice = lab.advice(french);

    assert_eq!(advice.current.value(), 0.87);
    assert_eq!(values(&advice), [0.80, 0.85, 0.87, 0.90, 0.95]);
}

#[test]
fn sem_respostas_suficientes_nao_ha_estimativa() {
    let lab = Lab::new();
    let french = lab.studied("Francês", 99, 5);

    assert_eq!(lab.advise(french), AdviceOutcome::NotEnough { missing: 1 });
}

#[test]
fn a_estimativa_se_repete_e_cards_novos_pesam_na_carga() {
    let lab = Lab::new();
    let french = lab.studied("Francês", 120, 0);
    for number in 0..200 {
        lab.world.basic(french, &format!("novo {number}"));
    }
    let without_new = lab.advice(french);
    assert_eq!(lab.advice(french), without_new);

    lab.world.limit(french, 10);
    let with_new = lab.advice(french);

    assert!(with_new.options[2].seconds_per_day > without_new.options[2].seconds_per_day);
}
