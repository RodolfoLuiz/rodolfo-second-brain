use std::sync::Arc;
use std::time::Duration;

use kernel::Clock;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc2822;

use crate::Wait;

pub(crate) const MAX_RETRIES: u32 = 5;
pub(crate) const MAX_OFFLINE_RETRIES: u32 = 3;
const MAX_BACKOFF: u64 = 64;
const MAX_RETRY_AFTER: Duration = Duration::from_secs(300);

#[derive(Default)]
pub(crate) struct Backoff {
    attempts: u32,
}

impl Backoff {
    pub fn reset(&mut self) {
        self.attempts = 0;
    }

    // Waits before another attempt, or says there is none left.
    pub fn pause(&mut self, wait: &dyn Wait, limit: u32, after: Option<Duration>) -> bool {
        if self.attempts >= limit || after.is_some_and(|after| after > MAX_RETRY_AFTER) {
            return false;
        }
        let base = Duration::from_secs((1_u64 << self.attempts).min(MAX_BACKOFF));
        let mut bytes = [0; 2];
        let _ = getrandom::fill(&mut bytes);
        let jitter = Duration::from_millis(u64::from(u16::from_le_bytes(bytes)) % 1000);
        wait.wait((base + jitter).max(after.unwrap_or_default()));
        self.attempts += 1;
        true
    }
}

pub(crate) fn retry_after(clock: &Arc<dyn Clock>, value: &str) -> Option<Duration> {
    if let Ok(seconds) = value.trim().parse() {
        return Some(Duration::from_secs(seconds));
    }
    let at = OffsetDateTime::parse(value.trim(), &Rfc2822).ok()?;
    (at - clock.now_utc()).try_into().ok()
}
