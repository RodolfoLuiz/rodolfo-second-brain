use kernel::Clock;
use time::{Duration, OffsetDateTime};

pub fn is_due(last_completed: Option<OffsetDateTime>, clock: &dyn Clock) -> bool {
    let now = clock.now_utc();
    // A date ahead of the clock would otherwise hold backups back until the clock catches up.
    last_completed.is_none_or(|last| now < last || now - last > Duration::hours(24))
}
