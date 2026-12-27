use std::fmt;
use std::str::FromStr;

use time::Duration;

use crate::CardError;

const MAX_DAYS: f32 = 36_500.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rating {
    Again,
    Hard,
    Good,
    Easy,
}

impl Rating {
    pub const ALL: [Self; 4] = [Self::Again, Self::Hard, Self::Good, Self::Easy];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answers<T> {
    pub again: T,
    pub hard: T,
    pub good: T,
    pub easy: T,
}

impl<T: Copy> Answers<T> {
    pub fn get(&self, rating: Rating) -> T {
        match rating {
            Rating::Again => self.again,
            Rating::Hard => self.hard,
            Rating::Good => self.good,
            Rating::Easy => self.easy,
        }
    }
}

// Steps are whole seconds, shorter than a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interval {
    Step { seconds: u32 },
    Days(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Retention(f64);

impl Retention {
    pub const DEFAULT: Self = Self(0.90);
    pub const MIN: f64 = 0.70;
    pub const LIMIT: f64 = 0.97;

    pub fn new(value: f64) -> Result<Self, CardError> {
        if value.is_nan() || value >= Self::LIMIT {
            return Err(CardError::RetentionTooHigh);
        }
        if value < Self::MIN {
            return Err(CardError::RetentionTooLow);
        }
        Ok(Self(value))
    }

    pub fn value(self) -> f64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LearningStep(u32);

impl LearningStep {
    pub const DEFAULT: Self = Self(10 * 60);

    pub fn new(step: Duration) -> Result<Self, CardError> {
        if step >= Duration::DAY {
            return Err(CardError::StepTooLong);
        }
        if step < Duration::MINUTE {
            return Err(CardError::StepTooShort);
        }
        Ok(Self(step.whole_seconds() as u32))
    }

    pub fn seconds(self) -> u32 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StudyOptions {
    pub retention: Retention,
    pub new_per_day: u32,
    pub step: LearningStep,
}

impl Default for StudyOptions {
    fn default() -> Self {
        Self {
            retention: Retention::DEFAULT,
            new_per_day: 20,
            step: LearningStep::DEFAULT,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MemoryState {
    pub stability: f32,
    pub difficulty: f32,
    pub short_stability: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModelId(String);

impl ModelId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for ModelId {
    type Err = SchedulerError;

    fn from_str(text: &str) -> Result<Self, SchedulerError> {
        if text.is_empty() {
            return Err(SchedulerError::InvalidModel);
        }
        Ok(Self(text.to_owned()))
    }
}

impl fmt::Display for ModelId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemoryModel {
    pub id: ModelId,
    pub algorithm: String,
    pub parameters: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Previous {
    pub memory: MemoryState,
    pub elapsed: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projection {
    pub memory: MemoryState,
    pub days: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Forecast {
    pub recall: Option<f32>,
    pub answers: Answers<Projection>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SchedulerError {
    #[error("o modelo de memória é inválido ou não é suportado")]
    InvalidModel,
    #[error("não foi possível calcular o próximo intervalo")]
    Calculation,
}

// The memory states of a forecast must not depend on the retention.
pub trait Scheduler: Send + Sync {
    fn default_model(&self) -> MemoryModel;
    fn forecast(
        &self,
        model: &MemoryModel,
        previous: Option<Previous>,
        retention: Retention,
    ) -> Result<Forecast, SchedulerError>;
}

// `step` is the learning step already capped to the end of the study day.
pub fn plan(forecast: &Forecast, step_seconds: u32) -> Answers<Interval> {
    let days = |projection: Projection| projection.days.round().clamp(1.0, MAX_DAYS) as u32;
    let hard = days(forecast.answers.hard);
    let good = days(forecast.answers.good).max(hard);
    let easy = days(forecast.answers.easy).max(good);
    Answers {
        again: Interval::Step { seconds: step_seconds },
        hard: Interval::Days(hard),
        good: Interval::Days(good),
        easy: Interval::Days(easy),
    }
}
