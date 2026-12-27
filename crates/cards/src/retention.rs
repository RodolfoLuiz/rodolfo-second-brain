use std::collections::BTreeMap;

use kernel::SpaceId;
use time::Duration;

use crate::service::now;
use crate::{
    Answers, CardError, Due, Entry, Interval, LogEntry, MemoryModel, MemoryState, Previous, Rating, Retention,
    Scheduler, StudyDay, StudyOptions, Tuning, TuningError, UnitId, plan,
};

const HORIZON_DAYS: i32 = 90;
const MIN_ANSWERS: u32 = 100;
const SUGGESTED: [f64; 4] = [0.80, 0.85, 0.90, 0.95];
// A card left open is not study time.
const SLOWEST_ANSWER_SECONDS: f64 = 60.0;
const MAX_STEPS_PER_DAY: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Workload {
    pub retention: Retention,
    // Averages over the coming days, learning steps included.
    pub seconds_per_day: f64,
    pub reviews_per_day: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RetentionAdvice {
    pub current: Retention,
    pub days: u32,
    pub options: Vec<Workload>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AdviceOutcome {
    NotEnough { missing: u32 },
    Ready(RetentionAdvice),
}

// Days are counted from today.
#[derive(Debug, Clone, Copy)]
struct Item {
    memory: Option<(MemoryState, i32)>,
    due: i32,
}

#[derive(Debug, Default)]
struct Profile {
    first: [u32; 4],
    recalled: [u32; 4],
    seconds: [f64; 4],
    answers: [u32; 4],
}

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((mixed ^ (mixed >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn pick(&mut self, counts: [u32; 4]) -> Rating {
        let total: u32 = counts.iter().sum();
        let mut left = self.next() * f64::from(total);
        for (rating, count) in Rating::ALL.into_iter().zip(counts) {
            left -= f64::from(count);
            if left < 0.0 {
                return rating;
            }
        }
        Rating::Good
    }
}

fn slot(rating: Rating) -> usize {
    match rating {
        Rating::Again => 0,
        Rating::Hard => 1,
        Rating::Good => 2,
        Rating::Easy => 3,
    }
}

impl Profile {
    // How this user rates and how long they take, from answers that were not undone.
    fn of(history: &[LogEntry]) -> Self {
        let undone: Vec<_> = history
            .iter()
            .filter_map(|entry| match entry.entry {
                Entry::Undo { answer } => Some(answer),
                Entry::Answer(_) => None,
            })
            .collect();
        let mut seen: BTreeMap<UnitId, ()> = BTreeMap::new();
        let mut profile = Self::default();
        for entry in history {
            let Entry::Answer(answer) = &entry.entry else {
                continue;
            };
            if undone.contains(&entry.id) {
                continue;
            }
            let index = slot(answer.rating);
            if seen.insert(entry.unit, ()).is_none() {
                profile.first[index] += 1;
            } else if answer.rating != Rating::Again {
                profile.recalled[index] += 1;
            }
            profile.seconds[index] += answer.response_time.as_secs_f64().min(SLOWEST_ANSWER_SECONDS);
            profile.answers[index] += 1;
        }
        profile
    }

    fn total(&self) -> u32 {
        self.answers.iter().sum()
    }

    fn cost(&self, rating: Rating) -> f64 {
        let index = slot(rating);
        if self.answers[index] > 0 {
            self.seconds[index] / f64::from(self.answers[index])
        } else {
            self.seconds.iter().sum::<f64>() / f64::from(self.total().max(1))
        }
    }
}

struct Simulation<'a> {
    scheduler: &'a dyn Scheduler,
    model: &'a MemoryModel,
    profile: &'a Profile,
    step_seconds: u32,
    retention: Retention,
}

impl Simulation<'_> {
    fn answer(
        &self,
        dice: &mut Dice,
        previous: Option<Previous>,
    ) -> Result<(Rating, Answers<Interval>, MemoryState), TuningError> {
        let forecast = self
            .scheduler
            .forecast(self.model, previous, self.retention)
            .map_err(CardError::from)?;
        let rating = match forecast.recall {
            None => dice.pick(self.profile.first),
            Some(recall) if dice.next() < f64::from(recall) => dice.pick(self.profile.recalled),
            Some(_) => Rating::Again,
        };
        let memory = forecast.answers.get(rating).memory;
        Ok((rating, plan(&forecast, self.step_seconds), memory))
    }

    // Seconds spent and answers given on one unit until the horizon.
    fn unit(&self, item: Item, dice: &mut Dice) -> Result<(f64, u32), TuningError> {
        let (mut seconds, mut answers) = (0.0, 0);
        let mut memory = item.memory;
        let mut day = item.due;
        while day < HORIZON_DAYS {
            let mut previous = memory.map(|(memory, last)| Previous {
                memory,
                elapsed: Duration::days(i64::from((day - last).max(0))),
            });
            let mut days = None;
            for _ in 0..MAX_STEPS_PER_DAY {
                let (rating, intervals, after) = self.answer(dice, previous)?;
                seconds += self.profile.cost(rating);
                answers += 1;
                memory = Some((after, day));
                match intervals.get(rating) {
                    Interval::Days(next) => {
                        days = Some(next);
                        break;
                    }
                    Interval::Step { seconds } => {
                        previous = Some(Previous {
                            memory: after,
                            elapsed: Duration::seconds(seconds.into()),
                        });
                    }
                }
            }
            day = day.saturating_add_unsigned(days.unwrap_or(1));
        }
        Ok((seconds, answers))
    }
}

impl Tuning<'_> {
    // Only estimates: the study's retention changes when the user sets it.
    pub fn suggest_retention(&self, space: SpaceId) -> Result<AdviceOutcome, TuningError> {
        let model = self.active(space)?.model;
        let profile = Profile::of(&self.history(space)?);
        if profile.total() < MIN_ANSWERS {
            let missing = MIN_ANSWERS - profile.total();
            return Ok(AdviceOutcome::NotEnough { missing });
        }
        let cards = self.ports.cards;
        let options: StudyOptions = cards.options(space).map_err(CardError::from)?.unwrap_or_default();
        let items = self.items(space, options.new_per_day)?;
        let mut values = SUGGESTED.to_vec();
        values.push(options.retention.value());
        values.sort_by(f64::total_cmp);
        values.dedup();
        let mut workloads = Vec::with_capacity(values.len());
        for value in values {
            let simulation = Simulation {
                scheduler: self.ports.scheduler,
                model: &model,
                profile: &profile,
                step_seconds: options.step.seconds(),
                retention: Retention::new(value)?,
            };
            let (mut seconds, mut answers) = (0.0, 0_u64);
            for (number, &item) in items.iter().enumerate() {
                // The same draws for every value, so that they differ only by the retention.
                let spent = simulation.unit(item, &mut Dice(number as u64))?;
                seconds += spent.0;
                answers += u64::from(spent.1);
            }
            workloads.push(Workload {
                retention: simulation.retention,
                seconds_per_day: seconds / f64::from(HORIZON_DAYS),
                reviews_per_day: answers as f64 / f64::from(HORIZON_DAYS),
            });
        }
        Ok(AdviceOutcome::Ready(RetentionAdvice {
            current: options.retention,
            days: HORIZON_DAYS.unsigned_abs(),
            options: workloads,
        }))
    }

    // Units not suspended: the scheduled ones, then the new ones at the daily limit.
    fn items(&self, space: SpaceId, new_per_day: u32) -> Result<Vec<Item>, TuningError> {
        let cards = self.ports.cards;
        let today = StudyDay::of(self.ports.clock, now(self.ports.clock));
        let mut states: BTreeMap<UnitId, _> = cards.states(space).map_err(CardError::from)?.into_iter().collect();
        let mut items = Vec::new();
        let mut fresh = 0_u32;
        for card in cards.cards(space).map_err(CardError::from)? {
            if card.suspended {
                continue;
            }
            for unit in card.units() {
                if let Some(state) = states.remove(&unit) {
                    let last = StudyDay::of(self.ports.clock, state.last_review).julian() - today.julian();
                    let due = match state.due {
                        Due::Day(day) => (day.julian() - today.julian()).max(0),
                        Due::At(_) => 0,
                    };
                    items.push(Item {
                        memory: Some((state.memory, last)),
                        due,
                    });
                } else if let Some(day) = fresh.checked_div(new_per_day) {
                    items.push(Item {
                        memory: None,
                        due: i32::try_from(day).unwrap_or(i32::MAX),
                    });
                    fresh += 1;
                }
            }
        }
        Ok(items)
    }
}
