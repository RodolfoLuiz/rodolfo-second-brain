#![allow(dead_code)]

use std::time::Duration as Took;

use cards::{
    Card, CardContent, CardError, Cards, LogEntry, Ports, Queue, QueueItem, Rating, Scope, StudyOptions, UnitId,
};
use kernel::SpaceId;
use testkit::{FakeClock, FakeScheduler, FakeSpaces, InMemoryCards, SequentialIds};
use time::macros::{datetime, offset};
use time::{Duration, OffsetDateTime, UtcOffset};

pub const START: OffsetDateTime = datetime!(2026-03-10 09:00 -3);
pub const BRT: UtcOffset = offset!(-3);

pub struct World {
    pub spaces: FakeSpaces,
    pub repository: InMemoryCards,
    pub clock: FakeClock,
    pub ids: SequentialIds,
}

impl World {
    pub fn new() -> Self {
        Self::at(START, BRT)
    }

    pub fn at(now: OffsetDateTime, offset: UtcOffset) -> Self {
        Self {
            spaces: FakeSpaces::default(),
            repository: InMemoryCards::default(),
            clock: FakeClock::new(now, offset),
            ids: SequentialIds::default(),
        }
    }

    pub fn cards(&self) -> Cards<'_> {
        Cards::new(Ports {
            repository: &self.repository,
            studies: &self.spaces,
            scheduler: &FakeScheduler,
            clock: &self.clock,
            ids: &self.ids,
        })
    }

    pub fn basic(&self, space: SpaceId, front: &str) -> Card {
        let content = CardContent::Basic {
            front: front.to_owned(),
            back: "verso".to_owned(),
        };
        ok(self.cards().create(space, content, None))
    }

    pub fn queue(&self, space: SpaceId) -> Queue {
        ok(self.cards().queue(Scope::Study(space)))
    }

    pub fn queued(&self, space: SpaceId) -> Vec<UnitId> {
        self.queue(space).items.iter().map(|item| item.unit).collect()
    }

    pub fn answer(&self, space: SpaceId, unit: UnitId, rating: Rating) -> LogEntry {
        let shown = ok(self.cards().present(space, unit));
        ok(self.cards().answer(&shown, rating, Took::from_secs(4)))
    }

    pub fn limit(&self, space: SpaceId, new_per_day: u32) {
        let options = StudyOptions {
            new_per_day,
            ..StudyOptions::default()
        };
        ok(self.cards().set_options(space, options));
    }

    pub fn pass(&self, by: Duration) {
        self.clock.advance(by);
    }
}

pub fn ok<T>(outcome: Result<T, CardError>) -> T {
    match outcome {
        Ok(value) => value,
        Err(error) => panic!("card operation: {error}"),
    }
}

pub fn unit(card: &Card) -> UnitId {
    let Some(unit) = card.units().next() else {
        panic!("a card without units");
    };
    unit
}

pub fn units(items: &[QueueItem]) -> Vec<UnitId> {
    items.iter().map(|item| item.unit).collect()
}
