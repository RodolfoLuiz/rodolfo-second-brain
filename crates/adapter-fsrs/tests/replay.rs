#![cfg(test)]

use std::collections::HashMap;
use std::time::Duration as Took;

use adapter_fsrs::FsrsScheduler;
use cards::{
    CardContent, CardError, CardState, Cards, Due, MemoryModel, Ports, Rating, Retention, Scheduler, Scope,
    StudyOptions, UnitId, replay,
};
use kernel::{Clock, SpaceId};
use proptest::prelude::*;
use testkit::{FakeClock, FakeSpaces, InMemoryCards, SequentialIds};
use time::macros::datetime;
use time::{Duration, UtcOffset};

#[derive(Debug, Clone)]
enum Step {
    Answer(usize, Rating),
    Undo,
    Wait(i64),
    Retention(u16),
    Offset(i8),
}

fn step() -> impl Strategy<Value = Step> {
    let rating = prop::sample::select(Rating::ALL.to_vec());
    let wait = prop_oneof![1..1_200_i64, 1_200..86_400_i64, 86_400..90 * 86_400_i64];
    prop_oneof![
        6 => (0..3_usize, rating).prop_map(|(unit, rating)| Step::Answer(unit, rating)),
        2 => Just(Step::Undo),
        3 => wait.prop_map(Step::Wait),
        1 => (700..970_u16).prop_map(Step::Retention),
        1 => (-12..=14_i8).prop_map(Step::Offset),
    ]
}

struct World {
    spaces: FakeSpaces,
    repository: InMemoryCards,
    clock: FakeClock,
    ids: SequentialIds,
}

impl World {
    fn new() -> (Self, SpaceId, Vec<UnitId>) {
        let world = Self {
            spaces: FakeSpaces::default(),
            repository: InMemoryCards::default(),
            clock: FakeClock::new(datetime!(2026-03-10 12:00 UTC), UtcOffset::UTC),
            ids: SequentialIds::default(),
        };
        let space = world.spaces.study("ML");
        let text = "{{c1::a}} {{c2::b}} {{c3::c}}".to_owned();
        let card = world.cards().create(space, CardContent::Cloze { text }, None);
        let units = card.expect("card").units().collect();
        (world, space, units)
    }

    fn cards(&self) -> Cards<'_> {
        Cards::new(Ports {
            repository: &self.repository,
            studies: &self.spaces,
            scheduler: &FsrsScheduler,
            clock: &self.clock,
            ids: &self.ids,
        })
    }

    fn state(&self, space: SpaceId, unit: UnitId) -> Option<CardState> {
        self.cards().state(space, unit).expect("state")
    }

    fn replayed(&self, space: SpaceId, unit: UnitId, model: &MemoryModel) -> Option<CardState> {
        let history = self.cards().history_of(space, unit).expect("history");
        replay(&FsrsScheduler, model, &history).expect("replay")
    }

    fn answer(&self, space: SpaceId, unit: UnitId, rating: Rating) {
        let shown = match self.cards().present(space, unit) {
            Err(CardError::NotDue) => {
                let due = match self.state(space, unit).expect("scheduled").due {
                    Due::At(at) => at,
                    Due::Day(day) => day.date().midnight().assume_utc() + Duration::hours(41),
                };
                self.clock.advance(due - self.clock.now_utc());
                self.cards().present(space, unit)
            }
            other => other,
        };
        let shown = shown.expect("present");
        self.cards()
            .answer(&shown, rating, Took::from_millis(1500))
            .expect("answer");
    }
}

fn other_model() -> MemoryModel {
    let mut model = FsrsScheduler.default_model();
    model.id = "teste/outro".parse().expect("id");
    for stability in &mut model.parameters[..4] {
        *stability *= 1.5;
    }
    model
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn recalcular_pelo_historico_da_o_mesmo_estado_que_passo_a_passo(steps in prop::collection::vec(step(), 1..60)) {
        let (world, space, units) = World::new();
        let model = FsrsScheduler.default_model();
        let mut before: Vec<(UnitId, Option<CardState>)> = Vec::new();

        for step in steps {
            match step {
                Step::Answer(index, rating) => {
                    let unit = units[index];
                    let previous = world.state(space, unit);
                    world.answer(space, unit, rating);
                    before.push((unit, previous));
                }
                Step::Undo => match world.cards().undo(Scope::Study(space)) {
                    Ok(entry) => {
                        let (unit, previous) = before.pop().expect("an answer to undo");
                        prop_assert_eq!(entry.unit, unit);
                        prop_assert_eq!(world.state(space, unit), previous);
                    }
                    Err(CardError::NothingToUndo) => prop_assert!(before.is_empty()),
                    Err(error) => prop_assert_eq!(error, CardError::UndoTooOld),
                },
                Step::Wait(seconds) => world.clock.advance(Duration::seconds(seconds)),
                Step::Retention(permille) => {
                    let options = StudyOptions {
                        retention: Retention::new(f64::from(permille) / 1000.0).expect("retention"),
                        ..StudyOptions::default()
                    };
                    world.cards().set_options(space, options).expect("options");
                }
                Step::Offset(hours) => {
                    world.clock.set_offset(UtcOffset::from_hms(hours, 0, 0).expect("offset"));
                }
            }
            for &unit in &units {
                prop_assert_eq!(world.replayed(space, unit, &model), world.state(space, unit));
            }
        }

        let scheduled: HashMap<UnitId, CardState> = units
            .iter()
            .filter_map(|&unit| world.state(space, unit).map(|state| (unit, state)))
            .collect();
        let changed = world.cards().recalculate(space, &other_model()).expect("recalculate");
        prop_assert_eq!(changed, scheduled.len());
        for (&unit, old) in &scheduled {
            let new = world.state(space, unit).expect("state");
            prop_assert_eq!(new.due, old.due);
            prop_assert_eq!(new.interval, old.interval);
            prop_assert_eq!(new.last_review, old.last_review);
            prop_assert_eq!(&new.model, &other_model().id);
            prop_assert_ne!(new.memory, old.memory);
        }
        world.cards().recalculate(space, &model).expect("back");
        for (&unit, old) in &scheduled {
            prop_assert_eq!(world.state(space, unit), Some(old.clone()));
        }
    }
}

#[test]
fn responder_com_um_estado_de_outro_modelo_usa_o_historico_no_modelo_atual() {
    let (world, space, units) = World::new();
    world.answer(space, units[0], Rating::Good);
    world.answer(space, units[0], Rating::Hard);
    world.cards().recalculate(space, &other_model()).expect("other");

    world.answer(space, units[0], Rating::Good);

    let model = FsrsScheduler.default_model();
    assert_eq!(world.replayed(space, units[0], &model), world.state(space, units[0]));
}
