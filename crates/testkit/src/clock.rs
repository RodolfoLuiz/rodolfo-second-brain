use std::sync::{Mutex, PoisonError};

use kernel::Clock;
use time::{Duration, OffsetDateTime, UtcOffset};

#[derive(Debug)]
pub struct FakeClock {
    state: Mutex<(OffsetDateTime, UtcOffset)>,
}

impl FakeClock {
    pub fn new(now: OffsetDateTime, offset: UtcOffset) -> Self {
        Self {
            state: Mutex::new((now.to_offset(UtcOffset::UTC), offset)),
        }
    }

    pub fn advance(&self, by: Duration) {
        self.lock().0 += by;
    }

    pub fn set_offset(&self, offset: UtcOffset) {
        self.lock().1 = offset;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, (OffsetDateTime, UtcOffset)> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Clock for FakeClock {
    fn now_utc(&self) -> OffsetDateTime {
        self.lock().0
    }

    fn local_offset(&self, _at: OffsetDateTime) -> UtcOffset {
        self.lock().1
    }
}
