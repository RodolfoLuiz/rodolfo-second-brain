use std::time::{Duration, Instant};

use cards::Interval;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stopwatch {
    since: Option<Instant>,
    total: Duration,
}

impl Stopwatch {
    pub fn started(now: Instant, running: bool) -> Self {
        Self {
            since: running.then_some(now),
            total: Duration::ZERO,
        }
    }

    pub fn set_running(&mut self, now: Instant, running: bool) {
        match (self.since, running) {
            (None, true) => self.since = Some(now),
            (Some(since), false) => {
                self.total += now.saturating_duration_since(since);
                self.since = None;
            }
            _ => {}
        }
    }

    pub fn elapsed(&self, now: Instant) -> Duration {
        self.total
            + self
                .since
                .map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }
}

pub fn interval_text(interval: Interval) -> String {
    match interval {
        Interval::Step { seconds } => minutes_text(seconds.div_ceil(60).max(1)),
        Interval::Days(1) => "1 dia".to_owned(),
        Interval::Days(days) => format!("{days} dias"),
    }
}

pub fn minutes_text(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

pub fn parse_retention(text: &str) -> Option<f64> {
    let text = text.trim().trim_end_matches('%').trim().replace(',', ".");
    let value: f64 = text.parse().ok()?;
    value.is_finite().then(|| value / 100.0)
}

pub fn percent(part: u32, total: u32) -> u32 {
    (u64::from(part) * 100).checked_div(total.into()).unwrap_or(0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answer_time_skips_the_time_in_the_background() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut watch = Stopwatch::started(start, true);
        watch.set_running(at(2), false);
        watch.set_running(at(5), false);
        assert_eq!(watch.elapsed(at(50)), Duration::from_secs(2));
        watch.set_running(at(60), true);
        watch.set_running(at(61), true);
        assert_eq!(watch.elapsed(at(63)), Duration::from_secs(5));
    }

    #[test]
    fn answer_time_of_a_card_shown_in_the_background_starts_on_return() {
        let start = Instant::now();
        let mut watch = Stopwatch::started(start, false);
        watch.set_running(start + Duration::from_secs(10), true);
        assert_eq!(watch.elapsed(start + Duration::from_secs(13)), Duration::from_secs(3));
    }

    #[test]
    fn intervals_are_written_in_minutes_hours_or_days() {
        let step = |seconds| interval_text(Interval::Step { seconds });
        assert_eq!(step(600), "10 min");
        assert_eq!(step(30), "1 min");
        assert_eq!(step(5400), "1 h 30 min");
        assert_eq!(step(7200), "2 h");
        assert_eq!(interval_text(Interval::Days(1)), "1 dia");
        assert_eq!(interval_text(Interval::Days(21)), "21 dias");
    }

    #[test]
    fn retention_is_typed_as_a_percentage() {
        assert_eq!(parse_retention("90"), Some(0.90));
        assert_eq!(parse_retention(" 97% "), Some(0.97));
        assert_eq!(parse_retention("92,5"), Some(0.925));
        assert_eq!(parse_retention("noventa"), None);
        assert_eq!(parse_retention(""), None);
    }

    #[test]
    fn observed_retention_is_rounded_down() {
        assert_eq!(percent(3, 4), 75);
        assert_eq!(percent(2, 3), 66);
        assert_eq!(percent(0, 0), 0);
    }
}
