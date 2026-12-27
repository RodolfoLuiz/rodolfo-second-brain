use kernel::Clock;
use time::{Date, Duration, OffsetDateTime, UtcOffset};

pub const ROLLOVER_HOUR: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StudyDay(Date);

impl StudyDay {
    pub fn at(instant: OffsetDateTime, offset: UtcOffset) -> Self {
        let shifted = instant
            .to_offset(offset)
            .saturating_sub(Duration::hours(i64::from(ROLLOVER_HOUR)));
        Self(shifted.date())
    }

    pub fn of(clock: &dyn Clock, instant: OffsetDateTime) -> Self {
        Self::at(instant, clock.local_offset(instant))
    }

    pub fn date(self) -> Date {
        self.0
    }

    pub fn julian(self) -> i32 {
        self.0.to_julian_day()
    }

    pub fn from_julian(day: i32) -> Option<Self> {
        Date::from_julian_day(day).ok().map(Self)
    }

    pub fn plus(self, days: u32) -> Self {
        let julian = self.julian().saturating_add_unsigned(days);
        Self::from_julian(julian).unwrap_or(Self(Date::MAX))
    }
}

pub fn next_rollover(clock: &dyn Clock, instant: OffsetDateTime) -> OffsetDateTime {
    let day = StudyDay::of(clock, instant).plus(1);
    let wall = day.date().midnight() + Duration::hours(i64::from(ROLLOVER_HOUR));
    let guess = wall.assume_offset(clock.local_offset(instant));
    // The offset may differ at the rollover itself when daylight saving changes in between.
    wall.assume_offset(clock.local_offset(guess))
}
