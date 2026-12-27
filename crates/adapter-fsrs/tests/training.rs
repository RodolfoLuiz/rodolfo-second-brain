#![cfg(test)]

mod support;

use adapter_fsrs::{FsrsScheduler, FsrsTrainer, paired_difference, training_set};
use cards::{
    Comparison, ModelTrainer, Rating, Retention, ReviewSequence, Scheduler, TrainerError, Trial, TuningOutcome,
};
use support::{Lab, Memory, START, User, history, sequences};
use time::{Duration, OffsetDateTime};

fn compare(study: &[ReviewSequence], others: &[ReviewSequence], cut: OffsetDateTime) -> Comparison {
    let model = FsrsScheduler.default_model();
    let trial = Trial {
        study,
        others,
        cut,
        active: &model,
    };
    FsrsTrainer.compare(trial).expect("comparison")
}

fn flip_from(sequences: &mut [ReviewSequence], from: OffsetDateTime, until: OffsetDateTime) -> usize {
    let mut flipped = 0;
    for review in sequences.iter_mut().flat_map(|sequence| sequence.reviews.iter_mut()) {
        if review.at >= from && review.at < until {
            review.rating = if review.rating == Rating::Again {
                Rating::Easy
            } else {
                Rating::Again
            };
            flipped += 1;
        }
    }
    flipped
}

#[test]
fn o_simulador_independente_concorda_com_a_crate_na_memoria_padrao() {
    let user = User::default_memory();
    let model = FsrsScheduler.default_model();
    for reviews in history(&user, 7, 600) {
        let (mut at, first) = reviews[0];
        let forecast = FsrsScheduler
            .forecast(&model, None, Retention::DEFAULT)
            .expect("forecast");
        let mut theirs = forecast.answers.get(first).memory;
        let mut ours: Memory = user.first(first);
        for &(next, rating) in &reviews[1..] {
            let elapsed = next - at;
            let previous = Some(cards::Previous {
                memory: theirs,
                elapsed,
            });
            let forecast = FsrsScheduler
                .forecast(&model, previous, Retention::DEFAULT)
                .expect("forecast");
            let days = elapsed.as_seconds_f64() / 86_400.0;
            let recall = f64::from(forecast.recall.expect("recall"));
            assert!(
                (recall - user.recall(ours, days)).abs() < 2e-3,
                "{recall} {}",
                user.recall(ours, days)
            );
            theirs = forecast.answers.get(rating).memory;
            ours = user.next(ours, days, rating);
            at = next;
        }
    }
}

#[test]
fn nenhuma_revisao_a_partir_do_corte_entra_no_treino_nem_de_outros_estudos() {
    let cut = START + Duration::days(90);
    let mut all = sequences(&history(&User::default_memory(), 1, 500), 0);
    all.extend(sequences(&history(&User::forgetful(), 2, 500), 10_000));

    let set = training_set(&all, Some(cut));

    let expected: usize = all
        .iter()
        .flat_map(|sequence| sequence.reviews.iter().skip(1))
        .filter(|review| review.at < cut)
        .count();
    assert_eq!(set.times().len(), expected);
    assert!(set.times().iter().all(|&at| at < cut));
    assert!(set.times().is_sorted());
    let kept: Vec<usize> = all
        .iter()
        .map(|sequence| sequence.reviews.iter().filter(|review| review.at < cut).count())
        .filter(|&reviews| reviews > 1)
        .collect();
    assert_eq!(set.history_lengths(), kept);
}

#[test]
fn o_futuro_de_outro_estudo_nao_muda_a_comparacao_e_o_passado_muda() {
    let cut = START + Duration::days(110);
    let study = sequences(&history(&User::forgetful(), 3, 700), 0);
    let mut others = sequences(&history(&User::retentive(), 4, 700), 10_000);
    let before = compare(&study, &others, cut);

    assert!(
        flip_from(
            &mut others,
            cut,
            OffsetDateTime::new_utc(time::Date::MAX, time::Time::MIDNIGHT)
        ) > 50
    );
    assert_eq!(compare(&study, &others, cut), before);

    assert!(flip_from(&mut others, START, cut) > 50);
    let after = compare(&study, &others, cut);
    assert_ne!(after.general, before.general);
    assert_eq!(after.study, before.study);
}

#[test]
fn treino_com_varios_estudos() {
    let french = history(&User::forgetful(), 5, 12_000);
    let ml = history(&User::forgetful(), 6, 3_000);
    let run = |french_text: &str, ml_text: &str| {
        let lab = Lab::new();
        let first = lab.study("Francês", french_text, &french);
        lab.study("ML", ml_text, &ml);
        let outcome = lab.tuning().evaluate(first).expect("evaluation");
        let TuningOutcome::Activated(evaluation) = outcome else {
            panic!("not activated: {outcome:?}");
        };
        let version = lab.tuning().active(first).expect("active");
        (
            evaluation.comparison,
            evaluation.general_training,
            version.model.parameters,
        )
    };

    let one = run("bonjour", "gradiente");
    let other = run("merci", "entropia");

    assert_eq!(one, other);
    assert!(one.1 > 12_000);
}

#[test]
fn a_comparacao_e_deterministica() {
    let study = sequences(&history(&User::forgetful(), 8, 600), 0);
    let cut = START + Duration::days(110);

    assert_eq!(compare(&study, &[], cut), compare(&study, &[], cut));
}

#[test]
fn sem_outros_estudos_o_candidato_geral_e_o_do_estudo() {
    let study = sequences(&history(&User::forgetful(), 9, 600), 0);

    let comparison = compare(&study, &[], START + Duration::days(110));

    assert_eq!(comparison.general, comparison.study);
    let difference = comparison.study.difference;
    assert!(difference.low <= difference.mean && difference.mean <= difference.high);
    let mean = comparison.study.log_loss - comparison.active_log_loss;
    assert!((difference.mean - mean).abs() < 1e-9);
}

#[test]
fn sem_validacao_nao_ha_comparacao() {
    let study = sequences(&history(&User::default_memory(), 10, 100), 0);
    let model = FsrsScheduler.default_model();
    let trial = Trial {
        study: &study,
        others: &[],
        cut: START + Duration::days(400),
        active: &model,
    };

    assert_eq!(FsrsTrainer.compare(trial), Err(TrainerError::NotEnoughData));
}

#[test]
fn o_bootstrap_sorteia_cards_e_nao_revisoes() {
    let by_card: Vec<(u32, f64)> = (0..40)
        .map(|card| (card, if card % 2 == 0 { -0.3 } else { 0.25 }))
        .collect();
    let repeated: Vec<(u32, f64)> = by_card.iter().flat_map(|&row| [row; 50]).collect();

    let once = paired_difference(&by_card);
    let many = paired_difference(&repeated);

    assert!((once.low - many.low).abs() < 1e-9 && (once.high - many.high).abs() < 1e-9);
    assert!(once.low < 0.0 && once.high > 0.0);
}

#[test]
fn o_intervalo_exclui_zero_quando_todos_os_cards_concordam() {
    let rows: Vec<(u32, f64)> = (0..60)
        .map(|card| (card, -0.05 - f64::from(card % 7) * 0.001))
        .collect();

    let difference = paired_difference(&rows);

    assert!(difference.high < 0.0);
    assert!(difference.low < difference.mean && difference.mean < difference.high);
}

#[test]
fn um_unico_card_nao_e_evidencia() {
    let difference = paired_difference(&[(1_u32, -0.5), (1, -0.1)]);

    assert_eq!((difference.low, difference.high), (f64::NEG_INFINITY, f64::INFINITY));
}
