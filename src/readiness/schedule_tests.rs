use std::time::{Duration, Instant};

use crate::config::Schedule;
use crate::readiness::backoff;
use crate::readiness::schedule::{LastCheck, due, failures, next};

/// What a check `seconds_ago` found.
fn last(seconds_ago: u64, generation: i64, ready: bool, failures: u32) -> LastCheck {
    LastCheck {
        at: Instant::now() - Duration::from_secs(seconds_ago),
        generation,
        ready,
        failures,
        reason: "Served",
        message: String::new(),
    }
}

fn now() -> Instant {
    Instant::now()
}

#[test]
fn a_publication_never_checked_is_due() {
    assert!(due(None, now(), 1, &Schedule::default()));
}

#[test]
fn nothing_is_checked_before_the_minimum_interval() {
    let schedule = Schedule {
        min_interval: 30,
        ..Schedule::default()
    };
    assert!(!due(Some(&last(29, 1, true, 0)), now(), 1, &schedule));
    assert!(!due(Some(&last(29, 1, false, 9)), now(), 1, &schedule));
    // Not even a new generation.
    assert!(!due(Some(&last(1, 1, true, 0)), now(), 2, &schedule));
    // The minimum interval over: the schedule of the route decides again.
    assert!(!due(Some(&last(30, 1, true, 0)), now(), 1, &schedule));
    assert!(due(Some(&last(30, 1, false, 1)), now(), 1, &schedule));
    assert!(due(Some(&last(30, 1, true, 0)), now(), 2, &schedule));
}

#[test]
fn a_served_route_is_checked_again_after_the_interval() {
    let schedule = Schedule::default();
    assert!(!due(Some(&last(299, 1, true, 0)), now(), 1, &schedule));
    assert!(due(Some(&last(300, 1, true, 0)), now(), 1, &schedule));
}

#[test]
fn a_failing_route_is_checked_again_after_its_backoff() {
    let schedule = Schedule::default();
    // One failure: `backoff` seconds, but never less than `minInterval`.
    assert!(!due(Some(&last(29, 1, false, 1)), now(), 1, &schedule));
    assert!(due(Some(&last(30, 1, false, 1)), now(), 1, &schedule));
    // Five failures: 5 * 2^4 = 80 seconds.
    assert!(!due(Some(&last(79, 1, false, 5)), now(), 1, &schedule));
    assert!(due(Some(&last(80, 1, false, 5)), now(), 1, &schedule));
    // Many failures: `maxBackoff` seconds, and no more.
    assert!(!due(Some(&last(119, 1, false, 40)), now(), 1, &schedule));
    assert!(due(Some(&last(120, 1, false, 40)), now(), 1, &schedule));
}

#[test]
fn a_new_generation_is_checked_as_soon_as_the_minimum_interval_allows() {
    let schedule = Schedule::default();
    assert!(due(Some(&last(31, 1, true, 0)), now(), 2, &schedule));
    assert!(!due(Some(&last(31, 2, true, 0)), now(), 2, &schedule));
}

#[test]
fn the_schedule_never_waits_longer_than_its_max_backoff() {
    let base = Duration::from_secs(5);
    let max = Duration::from_secs(120);
    assert_eq!(backoff::delay(0, base, max), Duration::ZERO);
    assert_eq!(backoff::delay(1, base, max), base);
    assert_eq!(backoff::delay(5, base, max), Duration::from_secs(80));
    assert_eq!(backoff::delay(50, base, max), max);
}

#[test]
fn the_time_left_tells_the_controller_when_to_come_back() {
    let schedule = Schedule::default();
    assert_eq!(next(None, now(), 1, &schedule), Duration::ZERO);
    // A failing route, one failure: `minInterval`, the backoff being shorter.
    assert_close(next(Some(&last(10, 1, false, 1)), now(), 1, &schedule), 20);
    // Five failures: 5 * 2^4 = 80 seconds, ten of them over.
    assert_close(next(Some(&last(10, 1, false, 5)), now(), 1, &schedule), 70);
    // A served route: the interval, less what passed.
    assert_close(next(Some(&last(100, 1, true, 0)), now(), 1, &schedule), 200);
    // A new generation: as soon as the minimum interval allows.
    assert_close(next(Some(&last(10, 1, true, 0)), now(), 2, &schedule), 20);
}

#[test]
fn a_clock_that_went_backwards_owes_the_whole_wait() {
    // `saturating_duration_since`: a last check that seems to be in the
    // future owes the full wait, and nothing overflows or turns negative.
    let schedule = Schedule::default();
    let future = LastCheck {
        at: now() + Duration::from_secs(60),
        generation: 1,
        ready: true,
        failures: 0,
        reason: "Served",
        message: String::new(),
    };
    assert_eq!(
        next(Some(&future), now(), 1, &schedule),
        schedule.interval()
    );
    assert!(!due(Some(&future), now(), 1, &schedule));
}

/// The time left is `seconds`, give or take what the test took to run.
fn assert_close(left: Duration, seconds: u64) {
    let right = Duration::from_secs(seconds);
    assert!(
        left <= right && right - left < Duration::from_millis(100),
        "{left:?} is not about {right:?}"
    );
}

#[test]
fn a_failure_counts_one_more_than_the_last_check_of_the_same_generation() {
    let before = last(1, 1, false, 4);
    assert_eq!(failures(Some(&before), 1, false), 5);
    assert_eq!(failures(Some(&last(1, 1, true, 0)), 1, false), 1);
    assert_eq!(failures(None, 1, false), 1);
}

#[test]
fn a_new_generation_starts_the_count_of_failures_again() {
    let before = last(1, 1, false, 4);
    assert_eq!(failures(Some(&before), 2, false), 1);
}

#[test]
fn a_route_found_served_has_no_failures_in_a_row() {
    assert_eq!(failures(Some(&last(1, 1, false, 4)), 1, true), 0);
    assert_eq!(failures(Some(&last(1, 1, false, 4)), 2, true), 0);
}
