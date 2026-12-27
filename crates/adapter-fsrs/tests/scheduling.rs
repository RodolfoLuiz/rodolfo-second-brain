#![cfg(test)]

use std::time::Duration as Took;

use adapter_fsrs::FsrsScheduler;
use cards::{
    Answers, CardContent, CardError, Cards, Due, Interval, LearningStep, MemoryModel, Ports, Previous, Rating,
    Retention, Scheduler, SchedulerError, Scope, StudyDay, StudyOptions, UnitId, plan,
};
use kernel::{Clock, SpaceId};
use proptest::prelude::*;
use testkit::{FakeClock, FakeSpaces, InMemoryCards, SequentialIds};
use time::macros::{datetime, offset};
use time::{Duration, OffsetDateTime};

struct World {
    spaces: FakeSpaces,
    repository: InMemoryCards,
    clock: FakeClock,
    ids: SequentialIds,
}

impl World {
    fn at(now: OffsetDateTime) -> Self {
        Self {
            spaces: FakeSpaces::default(),
            repository: InMemoryCards::default(),
            clock: FakeClock::new(now, offset!(-3)),
            ids: SequentialIds::default(),
        }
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

    fn card(&self, space: SpaceId) -> UnitId {
        let content = CardContent::Basic {
            front: "p".to_owned(),
            back: "r".to_owned(),
        };
        let card = self.cards().create(space, content, None).expect("card");
        card.units().next().expect("unit")
    }

    fn answer(&self, space: SpaceId, unit: UnitId, rating: Rating) -> Interval {
        let shown = self.cards().present(space, unit).expect("present");
        let expected = shown.intervals().get(rating);
        self.cards().answer(&shown, rating, Took::from_secs(3)).expect("answer");
        let state = self.cards().state(space, unit).expect("state").expect("scheduled");
        assert_eq!(state.interval, expected);
        expected
    }

    fn wait_until_due(&self, space: SpaceId, unit: UnitId) {
        let due = match self.cards().state(space, unit).expect("state").map(|state| state.due) {
            Some(Due::At(at)) => at,
            Some(Due::Day(day)) => day.date().midnight().assume_offset(offset!(-3)) + Duration::hours(12),
            None => return,
        };
        self.clock.advance((due - self.clock.now_utc()).max(Duration::ZERO));
    }

    fn queued(&self, space: SpaceId) -> Vec<UnitId> {
        let queue = self.cards().queue(Scope::Study(space)).expect("queue");
        queue.items.iter().map(|item| item.unit).collect()
    }
}

const NOON: OffsetDateTime = datetime!(2026-03-10 12:00 -3);
const TEN_MINUTES: Interval = Interval::Step { seconds: 600 };

#[test]
fn errar_um_card() {
    let world = World::at(NOON);
    let french = world.spaces.study("Francês");
    let card = world.card(french);
    assert_eq!(world.answer(french, card, Rating::Again), TEN_MINUTES);
    world.clock.advance(Duration::minutes(10));
    assert_eq!(world.queued(french), [card]);
    world.answer(french, card, Rating::Good);
    let Some(Due::Day(day)) = world.cards().state(french, card).expect("state").map(|state| state.due) else {
        panic!("a review");
    };
    world
        .clock
        .advance(day.date().midnight().assume_offset(offset!(-3)) + Duration::hours(12) - world.clock.now_utc());
    let today = StudyDay::of(&world.clock, world.clock.now_utc());

    assert_eq!(world.answer(french, card, Rating::Again), TEN_MINUTES);
    assert_eq!(world.queued(french), []);
    world.clock.advance(Duration::minutes(10));

    assert_eq!(world.queued(french), [card]);
    assert_eq!(StudyDay::of(&world.clock, world.clock.now_utc()), today);
}

#[test]
fn errar_perto_da_virada_ainda_volta_no_mesmo_dia_de_estudo() {
    let world = World::at(datetime!(2026-03-11 03:55 -3));
    let french = world.spaces.study("Francês");
    let card = world.card(french);
    let today = StudyDay::of(&world.clock, world.clock.now_utc());

    let applied = world.answer(french, card, Rating::Again);

    assert_eq!(applied, Interval::Step { seconds: 299 });
    world.clock.advance(Duration::seconds(299));
    assert_eq!(world.queued(french), [card]);
    assert_eq!(StudyDay::of(&world.clock, world.clock.now_utc()), today);
    let at_the_last_second = world.answer(french, card, Rating::Again);
    assert_eq!(at_the_last_second, Interval::Step { seconds: 0 });
    assert_eq!(world.queued(french), [card]);
}

#[test]
fn o_intervalo_aplicado_e_o_mostrado_mesmo_respondendo_depois() {
    let world = World::at(NOON);
    let french = world.spaces.study("Francês");
    let card = world.card(french);
    let shown = world.cards().present(french, card).expect("present");
    world.clock.advance(Duration::minutes(59));

    let entry = world
        .cards()
        .answer(&shown, Rating::Good, Took::from_secs(1))
        .expect("answer");

    assert_eq!(entry.at, NOON);
    let state = world.cards().state(french, card).expect("state").expect("scheduled");
    assert_eq!(state.interval, shown.intervals().good);

    let other = world.card(french);
    let stale = world.cards().present(french, other).expect("present");
    world.clock.advance(Duration::hours(1) + Duration::seconds(1));
    let late = world.cards().answer(&stale, Rating::Good, Took::from_secs(1));
    assert_eq!(late.map(|_| ()), Err(CardError::PresentationExpired));
}

#[test]
fn retencao_padrao() {
    let world = World::at(NOON);
    let french = world.spaces.study("Francês");

    let options = world.cards().options(french).expect("options");

    assert_eq!(options.retention.value(), 0.90);
    assert_eq!(options.step.seconds(), 600);
}

#[test]
fn retencao_de_97_ou_mais_e_recusada() {
    for value in [0.97, 0.975, 0.99, 1.0, 2.0, f64::NAN, f64::INFINITY] {
        let refused = Retention::new(value).expect_err("too high");
        assert_eq!(refused, CardError::RetentionTooHigh, "{value}");
        assert!(refused.to_string().contains("excessiva"), "{refused}");
    }
    for value in [0.69, 0.0, -1.0] {
        assert_eq!(Retention::new(value), Err(CardError::RetentionTooLow), "{value}");
    }
    for value in [0.70, 0.85, 0.969] {
        assert_eq!(Retention::new(value).map(Retention::value), Ok(value));
    }
}

#[test]
fn passo_longo() {
    for step in [Duration::days(1), Duration::hours(25), Duration::days(4)] {
        let refused = LearningStep::new(step).expect_err("too long");
        assert_eq!(refused, CardError::StepTooLong, "{step}");
    }
    for step in [Duration::ZERO, Duration::seconds(59), Duration::seconds(-600)] {
        assert_eq!(LearningStep::new(step), Err(CardError::StepTooShort), "{step}");
    }
    let longest = LearningStep::new(Duration::days(1) - Duration::SECOND).expect("same day");
    assert_eq!(longest.seconds(), 86_399);
}

fn retention(value: f64) -> Retention {
    Retention::new(value).expect("retention")
}

fn model() -> MemoryModel {
    FsrsScheduler.default_model()
}

fn buttons(previous: Option<Previous>, desired: f64) -> Answers<Interval> {
    let forecast = FsrsScheduler
        .forecast(&model(), previous, retention(desired))
        .expect("forecast");
    plan(&forecast, 600)
}

fn history() -> impl Strategy<Value = Vec<(Rating, i64)>> {
    let rating = prop::sample::select(Rating::ALL.to_vec());
    let elapsed = prop_oneof![0..86_400_i64, 86_400..3_000 * 86_400_i64];
    prop::collection::vec((rating, elapsed), 0..25)
}

fn replayed(history: &[(Rating, i64)], last_elapsed: i64) -> Option<Previous> {
    let mut memory = None;
    for &(rating, elapsed) in history {
        let previous = memory.map(|memory| Previous {
            memory,
            elapsed: Duration::seconds(elapsed),
        });
        let forecast = FsrsScheduler
            .forecast(&model(), previous, Retention::DEFAULT)
            .expect("forecast");
        memory = Some(forecast.answers.get(rating).memory);
    }
    memory.map(|memory| Previous {
        memory,
        elapsed: Duration::seconds(last_elapsed),
    })
}

fn order(interval: Interval) -> u64 {
    match interval {
        Interval::Step { seconds } => u64::from(seconds),
        Interval::Days(days) => u64::from(days) * 86_400,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn retencao_maior_nunca_aumenta_o_intervalo_no_agendador(steps in history(), elapsed in 0..3_000 * 86_400_i64, low in 7000..9699_u32, more in 1..2700_u32) {
        let high = (low + more).min(9699);
        let previous = replayed(&steps, elapsed);

        let relaxed = buttons(previous, f64::from(low) / 10_000.0);
        let strict = buttons(previous, f64::from(high) / 10_000.0);

        for rating in Rating::ALL {
            prop_assert!(order(strict.get(rating)) <= order(relaxed.get(rating)), "{rating:?} {strict:?} {relaxed:?}");
        }
    }

    #[test]
    fn os_quatro_intervalos_seguem_a_ordem_das_avaliacoes(steps in history(), elapsed in 0..3_000 * 86_400_i64, desired in 7000..9699_u32) {
        let shown = buttons(replayed(&steps, elapsed), f64::from(desired) / 10_000.0);

        prop_assert!(order(shown.again) < 86_400);
        prop_assert!(order(shown.again) <= order(shown.hard));
        prop_assert!(order(shown.hard) <= order(shown.good));
        prop_assert!(order(shown.good) <= order(shown.easy));
        prop_assert!(order(shown.hard) >= 86_400);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn retencao_maior(steps in history(), elapsed_after in 0..400_i64, low in 700..969_u32, more in 1..270_u32) {
        let high = (low + more).min(969);
        let world = World::at(NOON);
        let french = world.spaces.study("Francês");
        let card = world.card(french);
        for (rating, elapsed) in steps {
            world.clock.advance(Duration::seconds(elapsed));
            world.wait_until_due(french, card);
            world.answer(french, card, rating);
        }
        world.wait_until_due(french, card);
        world.clock.advance(Duration::days(elapsed_after));
        let shown = |permille: u32| {
            let options = StudyOptions {
                retention: retention(f64::from(permille) / 1000.0),
                ..StudyOptions::default()
            };
            world.cards().set_options(french, options).expect("options");
            world.cards().present(french, card).map(|shown| shown.intervals())
        };

        let relaxed = shown(low).expect("relaxed");
        let strict = shown(high).expect("strict");

        for rating in Rating::ALL {
            prop_assert!(order(strict.get(rating)) <= order(relaxed.get(rating)), "{rating:?} {strict:?} {relaxed:?}");
        }
    }
}

#[test]
fn o_mesmo_historico_da_sempre_o_mesmo_resultado() {
    let previous = replayed(&[(Rating::Good, 0), (Rating::Hard, 5 * 86_400)], 86_400 * 9);
    let once = FsrsScheduler.forecast(&model(), previous, Retention::DEFAULT);

    for _ in 0..50 {
        assert_eq!(FsrsScheduler.forecast(&model(), previous, Retention::DEFAULT), once);
    }
}

#[test]
fn o_modelo_padrao_e_identificavel_e_so_o_fsrs7_e_aceito() {
    let model = model();

    assert_eq!(model.id.as_str(), "fsrs-7/padrao-crate-7.0.0");
    assert_eq!(model.algorithm, "fsrs-7");
    assert_eq!(model.parameters.len(), 34);
    let forecast = |model: MemoryModel| FsrsScheduler.forecast(&model, None, Retention::DEFAULT).map(|_| ());
    let invalid = Err(SchedulerError::InvalidModel);
    let shorter = MemoryModel {
        parameters: model.parameters[..21].to_vec(),
        ..model.clone()
    };
    let empty = MemoryModel {
        parameters: Vec::new(),
        ..model.clone()
    };
    let other = MemoryModel {
        algorithm: "fsrs-6".to_owned(),
        ..model.clone()
    };
    let broken = MemoryModel {
        parameters: vec![f32::NAN; 34],
        ..model
    };
    for rejected in [shorter, empty, other, broken] {
        assert_eq!(forecast(rejected), invalid);
    }
}

#[test]
fn a_chance_prevista_cai_com_o_tempo_e_nao_existe_em_card_novo() {
    let recall = |previous| {
        let forecast = FsrsScheduler.forecast(&model(), previous, Retention::DEFAULT);
        forecast.expect("forecast").recall
    };
    let soon = recall(replayed(&[(Rating::Good, 0)], 86_400)).expect("recall");
    let late = recall(replayed(&[(Rating::Good, 0)], 86_400 * 100)).expect("recall");

    assert_eq!(recall(None), None);
    assert!(0.0 < late && late < soon && soon < 1.0, "{late} {soon}");
}

#[test]
fn trocar_a_retencao_vale_so_dali_em_diante() {
    let world = World::at(NOON);
    let french = world.spaces.study("Francês");
    let card = world.card(french);
    world.answer(french, card, Rating::Easy);
    let before = world.cards().state(french, card).expect("state");
    let strict = StudyOptions {
        retention: retention(0.96),
        ..StudyOptions::default()
    };

    world.cards().set_options(french, strict).expect("options");

    assert_eq!(world.cards().state(french, card).expect("state"), before);
}
