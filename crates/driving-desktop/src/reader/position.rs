use std::time::{Duration, Instant};

use kernel::Cfi;

pub const IDLE: Duration = Duration::from_millis(800);
pub const LONGEST: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Default)]
pub struct Position {
    stored: Option<Cfi>,
    pending: Option<(Cfi, Instant, Instant)>,
}

impl Position {
    pub fn saved(stored: Option<Cfi>) -> Self {
        Self { stored, pending: None }
    }

    pub fn moved(&mut self, cfi: Cfi, now: Instant) {
        if self.stored.as_ref() == Some(&cfi) {
            self.pending = None;
            return;
        }
        let since = self.pending.as_ref().map_or(now, |(_, since, _)| *since);
        self.pending = Some((cfi, since, now));
    }

    pub fn due(&self, now: Instant) -> Option<Cfi> {
        let (cfi, since, last) = self.pending.as_ref()?;
        let due = now.duration_since(*last) >= IDLE || now.duration_since(*since) >= LONGEST;
        due.then(|| cfi.clone())
    }

    pub fn flush(&self) -> Option<Cfi> {
        self.pending.as_ref().map(|(cfi, ..)| cfi.clone())
    }

    pub fn written(&mut self, cfi: Cfi) {
        if self.flush().as_ref() == Some(&cfi) {
            self.pending = None;
        }
        self.stored = Some(cfi);
    }
}
