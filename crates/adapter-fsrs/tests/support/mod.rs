#![allow(dead_code)]

// FSRS-7 written again in f64: the reviews must not come from the code under test.

use std::time::Duration as Took;

use adapter_fsrs::{FsrsScheduler, FsrsTrainer};
use cards::{
    Answer, CardContent, CardRepository, Cards, Commit, Entry, LogEntry, MemoryModel, PastReview, Ports, Previous,
    Rating, Retention, ReviewSequence, Scheduler, StudyDay, Tuning, TuningPorts, UnitId, plan,
};
use kernel::{ReviewId, SpaceId};
use testkit::{FakeClock, FakeSpaces, InMemoryCards, InMemoryModels, SequentialIds};
use time::macros::datetime;
use time::{Duration, OffsetDateTime, UtcOffset};

pub const START: OffsetDateTime = datetime!(2026-01-05 12:00 UTC);

#[derive(Debug, Clone)]
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5851_F42D_4C95_7F2D)
    }

    pub fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Memory {
    pub slow: f64,
    pub fast: f64,
    pub difficulty: f64,
}

#[derive(Debug, Clone)]
pub struct User {
    pub w: Vec<f64>,
}

const S_MIN: f64 = 0.0001;
const S_MAX: f64 = 36_500.0;

impl User {
    pub fn default_memory() -> Self {
        let parameters = FsrsScheduler.default_model().parameters;
        Self {
            w: parameters.into_iter().map(f64::from).collect(),
        }
    }

    // Forgets much faster than the default: weaker first memories and slower growth.
    pub fn forgetful() -> Self {
        let mut user = Self::default_memory();
        user.w[..4].iter_mut().for_each(|stability| *stability *= 0.3);
        user.w[7] -= 0.7;
        user.w[15] -= 0.7;
        user
    }

    pub fn retentive() -> Self {
        let mut user = Self::default_memory();
        user.w[..4].iter_mut().for_each(|stability| *stability *= 3.0);
        user.w[7] += 0.5;
        user.w[15] += 0.5;
        user
    }

    fn initial_difficulty(&self, grade: f64) -> f64 {
        self.w[4] - (self.w[5] * (grade - 1.0)).exp() + 1.0
    }

    pub fn first(&self, rating: Rating) -> Memory {
        let grade = grade(rating);
        let slow = self.w[grade as usize - 1].clamp(S_MIN, S_MAX);
        Memory {
            slow,
            fast: (slow * 0.8).clamp(S_MIN, S_MAX),
            difficulty: self.initial_difficulty(grade).clamp(1.0, 10.0),
        }
    }

    pub fn recall(&self, memory: Memory, days: f64) -> f64 {
        let w = &self.w;
        let fast_decay = -(w[23] * memory.fast.powf(w[33] - 0.3)).clamp(0.01, 0.95);
        let fast_factor = (w[25].ln() / fast_decay).min(60.0).exp() - 1.0;
        let fast = (1.0 + fast_factor * (days / memory.fast)).powf(fast_decay);
        let slow_decay = -w[24].clamp(0.01, 0.95);
        let slow_factor = w[26].powf(1.0 / slow_decay) - 1.0;
        let timescale = ((memory.difficulty - 5.0) * (w[32] - 0.3)).exp();
        let slow = (1.0 + slow_factor * timescale * (days / memory.slow)).powf(slow_decay);
        let fast_weight = w[27] * memory.fast.powf(-w[29]);
        let slow_weight = w[28] * memory.slow.powf(w[30]) * ((memory.difficulty - 5.0) * (w[31] - 0.5)).exp();
        let mixed = (fast_weight * fast + slow_weight * slow) / (fast_weight + slow_weight);
        mixed * (1.0 - 2e-5) + 1e-5
    }

    fn stability(&self, from: usize, s: f64, difficulty: f64, recall: f64, rating: Rating) -> f64 {
        let w = &self.w[from..from + 8];
        let forgot = 1.0 - recall;
        let lapsed = s.min(w[3] * ((s + 1.0).powf(w[4]) - 1.0) * (forgot * w[5]).exp());
        if rating == Rating::Again {
            return lapsed.clamp(S_MIN, S_MAX);
        }
        let bonus = match rating {
            Rating::Hard => w[6],
            Rating::Easy => w[7],
            _ => 1.0,
        };
        let growth = (w[0] - 1.5).exp() * (11.0 - difficulty) * s.powf(-w[1]) * ((forgot * w[2]).exp() - 1.0) * bonus;
        lapsed.max(s * (growth + 1.0)).clamp(S_MIN, S_MAX)
    }

    pub fn next(&self, memory: Memory, days: f64, rating: Rating) -> Memory {
        let recall = self.recall(memory, days);
        let slow = self.stability(7, memory.slow, memory.difficulty, recall, rating);
        let fast_decay = -(self.w[23] * memory.fast.powf(self.w[33] - 0.3)).clamp(0.01, 0.95);
        let fast_factor = (self.w[25].ln() / fast_decay).min(60.0).exp() - 1.0;
        let fast_recall = (1.0 + fast_factor * (days / memory.fast)).powf(fast_decay);
        let mut fast = self.stability(15, memory.fast, memory.difficulty, fast_recall, rating);
        if rating == Rating::Again {
            fast = fast.min(slow * 0.8);
        }
        let mut step = -self.w[6] * (grade(rating) - 3.0);
        if rating == Rating::Again {
            step *= recall + 0.1;
        }
        let damped = memory.difficulty + (10.0 - memory.difficulty) * step / 9.0;
        let difficulty = (self.initial_difficulty(4.0) * 0.01 + damped * 0.99).clamp(1.0, 10.0);
        Memory {
            slow,
            fast: fast.clamp(S_MIN, S_MAX),
            difficulty,
        }
    }
}

fn grade(rating: Rating) -> f64 {
    match rating {
        Rating::Again => 1.0,
        Rating::Hard => 2.0,
        Rating::Good => 3.0,
        Rating::Easy => 4.0,
    }
}

fn pick(dice: &mut Dice, again: f64, hard: f64, good: f64) -> Rating {
    let roll = dice.next();
    if roll < again {
        Rating::Again
    } else if roll < again + hard {
        Rating::Hard
    } else if roll < again + hard + good {
        Rating::Good
    } else {
        Rating::Easy
    }
}

const HORIZON_DAYS: f64 = 150.0;

// One card studied as the app would schedule it, with the default model, by a user with `user` memory.
fn card_reviews(user: &User, dice: &mut Dice) -> Vec<(OffsetDateTime, Rating)> {
    let model = FsrsScheduler.default_model();
    let end = START + Duration::days(HORIZON_DAYS as i64);
    let mut at = START + Duration::seconds((dice.next() * (HORIZON_DAYS - 10.0) * 86_400.0) as i64);
    let mut rating = pick(dice, 0.2, 0.1, 0.6);
    let mut hidden = user.first(rating);
    let mut planned = step(&model, None, rating);
    let mut reviews = vec![(at, rating)];
    loop {
        let wait = match planned.1 {
            cards::Interval::Step { seconds } => Duration::seconds(i64::from(seconds) + (dice.next() * 300.0) as i64),
            cards::Interval::Days(days) => {
                let late = if dice.next() < 0.1 {
                    1 + (dice.next() * 3.0) as u32
                } else {
                    0
                };
                Duration::days(i64::from(days + late)) + Duration::seconds(((dice.next() - 0.5) * 36_000.0) as i64)
            }
        };
        at += wait;
        if at >= end {
            return reviews;
        }
        let days = wait.as_seconds_f64() / 86_400.0;
        rating = if dice.next() < user.recall(hidden, days) {
            pick(dice, 0.0, 0.15, 0.75)
        } else {
            Rating::Again
        };
        hidden = user.next(hidden, days, rating);
        planned = step(&model, Some((planned.0, wait)), rating);
        reviews.push((at, rating));
    }
}

fn step(
    model: &MemoryModel,
    previous: Option<(cards::MemoryState, Duration)>,
    rating: Rating,
) -> (cards::MemoryState, cards::Interval) {
    let previous = previous.map(|(memory, elapsed)| Previous { memory, elapsed });
    let forecast = FsrsScheduler.forecast(model, previous, Retention::DEFAULT);
    let forecast = forecast.expect("forecast");
    (forecast.answers.get(rating).memory, plan(&forecast, 600).get(rating))
}

// Whole cards until the study has at least `scored` reviews that a model can predict.
pub fn history(user: &User, seed: u64, scored: usize) -> Vec<Vec<(OffsetDateTime, Rating)>> {
    let mut dice = Dice::new(seed);
    let mut cards = Vec::new();
    let mut total = 0;
    while total < scored {
        let reviews = card_reviews(user, &mut dice);
        total += reviews.len() - 1;
        cards.push(reviews);
    }
    cards
}

pub struct Lab {
    pub spaces: FakeSpaces,
    pub cards: InMemoryCards,
    pub models: InMemoryModels,
    pub clock: FakeClock,
    pub ids: SequentialIds,
}

impl Lab {
    pub fn new() -> Self {
        Self {
            spaces: FakeSpaces::default(),
            cards: InMemoryCards::default(),
            models: InMemoryModels::default(),
            clock: FakeClock::new(START + Duration::days(HORIZON_DAYS as i64 + 1), UtcOffset::UTC),
            ids: SequentialIds::default(),
        }
    }

    pub fn tuning(&self) -> Tuning<'_> {
        Tuning::new(TuningPorts {
            cards: &self.cards,
            models: &self.models,
            studies: &self.spaces,
            scheduler: &FsrsScheduler,
            trainer: &FsrsTrainer,
            clock: &self.clock,
            ids: &self.ids,
        })
    }

    pub fn study(&self, name: &str, text: &str, history: &[Vec<(OffsetDateTime, Rating)>]) -> SpaceId {
        let space = self.spaces.study(name);
        let model = FsrsScheduler.default_model();
        let cards = Cards::new(Ports {
            repository: &self.cards,
            studies: &self.spaces,
            scheduler: &FsrsScheduler,
            clock: &self.clock,
            ids: &self.ids,
        });
        for (number, reviews) in history.iter().enumerate() {
            let content = CardContent::Basic {
                front: format!("{text} {number}"),
                back: text.to_owned(),
            };
            let card = cards.create(space, content, None).expect("card");
            let unit = card.units().next().expect("unit");
            for (index, &(at, rating)) in reviews.iter().enumerate() {
                let entry = LogEntry {
                    id: ReviewId::from(kernel::IdGenerator::next_id(&self.ids)),
                    space,
                    unit,
                    seq: index as u64 + 1,
                    at,
                    study_day: StudyDay::at(at, UtcOffset::UTC),
                    entry: Entry::Answer(Answer {
                        rating,
                        response_time: Took::from_secs(4),
                        previous: None,
                        interval: cards::Interval::Days(1),
                        recall: None,
                        model: model.id.clone(),
                    }),
                };
                let commit = Commit {
                    entry: &entry,
                    state: None,
                    model: &model,
                    card_revision: None,
                };
                self.cards.record(commit).expect("record");
            }
        }
        space
    }
}

pub fn sequences(history: &[Vec<(OffsetDateTime, Rating)>], first: u64) -> Vec<ReviewSequence> {
    history
        .iter()
        .enumerate()
        .map(|(number, reviews)| ReviewSequence {
            unit: unit(first + number as u64),
            reviews: reviews.iter().map(|&(at, rating)| PastReview { at, rating }).collect(),
        })
        .collect()
}

pub fn unit(number: u64) -> UnitId {
    let ids = SequentialIds::default();
    let mut id = kernel::IdGenerator::next_id(&ids);
    for _ in 0..number {
        id = kernel::IdGenerator::next_id(&ids);
    }
    UnitId {
        card: kernel::CardId::from(id),
        face: cards::Face::Forward,
    }
}
