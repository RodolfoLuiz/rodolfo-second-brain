#![cfg(test)]

mod support;

use cards::{AdviceOutcome, CardRepository, Due, RetentionAdvice, StudyDay, StudyOptions};
use kernel::{Clock, SpaceId};
use support::{Lab, User, history};
use time::UtcOffset;

// A study with scheduled cards spread over the next month.
fn studied(lab: &Lab, scored: usize) -> SpaceId {
    let reviews = history(&User::default_memory(), 11, scored);
    let space = lab.study("Francês", "a", &reviews);
    let model = cards::Scheduler::default_model(&adapter_fsrs::FsrsScheduler);
    let today = StudyDay::at(lab.clock.now_utc(), UtcOffset::UTC);
    for (number, card) in lab.cards.cards(space).expect("cards").iter().enumerate() {
        let unit = card.units().next().expect("unit");
        let past = lab.cards.unit_history(space, unit).expect("history");
        let replayed = cards::replay(&adapter_fsrs::FsrsScheduler, &model, &past).expect("replay");
        let mut state = replayed.expect("state");
        state.due = Due::Day(today.plus(number as u32 % 30));
        let seq = past.len() as u64;
        lab.cards.save_state(space, unit, seq, &state, &model).expect("state");
    }
    lab.cards.set_options(space, StudyOptions::default()).expect("options");
    space
}

fn advice(lab: &Lab, space: SpaceId) -> RetentionAdvice {
    match lab.tuning().suggest_retention(space).expect("advice") {
        AdviceOutcome::Ready(advice) => advice,
        other => panic!("no advice: {other:?}"),
    }
}

#[test]
fn com_o_fsrs_pedir_mais_retencao_custa_mais_tempo() {
    let lab = Lab::new();
    let french = studied(&lab, 2_000);

    let options = advice(&lab, french).options;

    assert_eq!(options.len(), 4);
    assert!(options[0].seconds_per_day > 0.0);
    assert!(options.is_sorted_by(|a, b| a.seconds_per_day < b.seconds_per_day));
    assert!(options.is_sorted_by(|a, b| a.reviews_per_day < b.reviews_per_day));
}
