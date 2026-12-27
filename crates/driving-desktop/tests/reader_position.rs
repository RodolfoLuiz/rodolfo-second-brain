#![cfg(test)]

use std::time::{Duration, Instant};

use driving_desktop::reader::position::{IDLE, LONGEST, Position};
use kernel::Cfi;

fn cfi(n: u32) -> Cfi {
    format!("epubcfi(/6/{n})").parse().expect("cfi")
}

#[test]
fn a_burst_of_page_turns_is_written_once_when_it_stops() {
    let start = Instant::now();
    let mut position = Position::default();
    for page in 0..20 {
        let now = start + Duration::from_millis(100) * page;
        position.moved(cfi(2 + page), now);
        assert_eq!(position.due(now), None);
    }
    let stopped = start + Duration::from_millis(1900) + IDLE;
    assert_eq!(position.due(stopped), Some(cfi(21)));
    position.written(cfi(21));
    assert_eq!(position.due(stopped + IDLE), None);
}

#[test]
fn continuous_reading_is_still_written_from_time_to_time() {
    let start = Instant::now();
    let mut position = Position::default();
    position.moved(cfi(2), start);
    let later = start + LONGEST;
    position.moved(cfi(4), later);
    assert_eq!(position.due(later), Some(cfi(4)));
}

#[test]
fn returning_to_the_saved_place_writes_nothing_and_flush_keeps_the_last_one() {
    let now = Instant::now();
    let mut position = Position::saved(Some(cfi(8)));
    position.moved(cfi(8), now);
    assert_eq!(position.flush(), None);
    position.moved(cfi(10), now);
    assert_eq!(position.flush(), Some(cfi(10)));
}
