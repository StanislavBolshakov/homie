use std::time::Duration;

use crate::readiness::backoff::delay;

const BASE: Duration = Duration::from_secs(5);
const MAX: Duration = Duration::from_secs(300);

#[test]
fn no_failure_is_no_wait() {
    assert_eq!(delay(0, BASE, MAX), Duration::ZERO);
}

#[test]
fn every_failure_doubles_the_wait() {
    let expected = [0, 5, 10, 20, 40, 80, 160, 300, 300];
    for (failures, seconds) in expected.iter().enumerate() {
        assert_eq!(
            delay(failures as u32, BASE, MAX),
            Duration::from_secs(*seconds),
            "{failures} failures"
        );
    }
}

#[test]
fn the_wait_never_exceeds_the_maximum() {
    assert_eq!(delay(u32::MAX, BASE, MAX), MAX);
    assert_eq!(delay(1, MAX, BASE), BASE);
}

#[test]
fn the_first_retry_is_not_longer_than_the_maximum() {
    let max = Duration::from_secs(2);
    assert_eq!(delay(1, BASE, max), max);
    assert_eq!(delay(50, BASE, max), max);
}
