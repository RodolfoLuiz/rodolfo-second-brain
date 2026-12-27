use kernel::SpaceId;
use time::OffsetDateTime;

use crate::{Answers, Forecast, Interval, MemoryModel, Prompt, UnitId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Study(SpaceId),
    AllStudies,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueItem {
    pub space: SpaceId,
    pub unit: UnitId,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Queue {
    pub items: Vec<QueueItem>,
    // Earliest learning step still waiting today.
    pub next_step_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Presentation {
    pub(crate) space: SpaceId,
    pub(crate) unit: UnitId,
    pub(crate) prompt: Prompt,
    pub(crate) at: OffsetDateTime,
    pub(crate) seq: u64,
    pub(crate) card_revision: u64,
    pub(crate) intervals: Answers<Interval>,
    pub(crate) previous_interval: Option<Interval>,
    pub(crate) forecast: Forecast,
    pub(crate) model: MemoryModel,
}

impl Presentation {
    pub fn unit(&self) -> UnitId {
        self.unit
    }

    pub fn prompt(&self) -> &Prompt {
        &self.prompt
    }

    pub fn intervals(&self) -> Answers<Interval> {
        self.intervals
    }
}
