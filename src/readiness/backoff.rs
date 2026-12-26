//! How long to wait before the next check of a route that is not ready. Pure.
//!
//! A failing route is not polled: the first failure waits `backoff`, every
//! next one twice as long, up to `maxBackoff`. A healthy route is checked on
//! the `interval` of the schedule instead, whatever this says.

use std::time::Duration;

/// The wait before the retry after `failures` failed checks in a row.
///
/// `0` failures is no wait. `1` is `base`, `2` is `base * 2`, and so on, never
/// more than `max`.
pub fn delay(failures: u32, base: Duration, max: Duration) -> Duration {
    if failures == 0 {
        return Duration::ZERO;
    }
    let doublings = failures.saturating_sub(1).min(31);
    base.saturating_mul(1u32 << doublings).min(max)
}
