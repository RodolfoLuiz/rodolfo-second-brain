use std::time::Duration;

use kernel::{ReviewId, SpaceId};
use time::OffsetDateTime;

use crate::{Interval, MemoryState, ModelId, Previous, Rating, StudyDay, UnitId};

#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub rating: Rating,
    pub response_time: Duration,
    pub previous: Option<Interval>,
    pub interval: Interval,
    pub recall: Option<f32>,
    pub model: ModelId,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Answer(Answer),
    Undo { answer: ReviewId },
}

#[derive(Debug, Clone, PartialEq)]
pub struct LogEntry {
    pub id: ReviewId,
    pub space: SpaceId,
    pub unit: UnitId,
    // Position in this unit's history, starting at 1.
    pub seq: u64,
    pub at: OffsetDateTime,
    pub study_day: StudyDay,
    pub entry: Entry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    At(OffsetDateTime),
    Day(StudyDay),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CardState {
    pub memory: MemoryState,
    pub model: ModelId,
    pub last_review: OffsetDateTime,
    pub interval: Interval,
    pub due: Due,
}

impl CardState {
    pub(crate) fn previous_at(&self, at: OffsetDateTime) -> Previous {
        Previous {
            memory: self.memory,
            elapsed: (at - self.last_review).max(time::Duration::ZERO),
        }
    }

    pub(crate) fn after(
        memory: MemoryState,
        model: ModelId,
        at: OffsetDateTime,
        day: StudyDay,
        interval: Interval,
    ) -> Self {
        let due = match interval {
            Interval::Step { seconds } => Due::At(at.saturating_add(time::Duration::seconds(seconds.into()))),
            Interval::Days(days) => Due::Day(day.plus(days)),
        };
        Self {
            memory,
            model,
            last_review: at,
            interval,
            due,
        }
    }
}
