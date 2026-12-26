//! When the active check of one publication is due. Pure.
//!
//! No route is checked more often than `minInterval`, whatever wakes the
//! queue. A ready route is checked again after `interval`, a route that is
//! not ready after its backoff, and never sooner than `minInterval`.

use std::time::{Duration, Instant};

use crate::config::Schedule;
use crate::readiness::backoff;

/// What is remembered of the last check of one publication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastCheck {
    /// When the check ran.
    pub at: Instant,
    /// The generation of the Exposure it ran for. A new generation is
    /// checked as soon as the minimum interval allows, and the count of the
    /// failures starts again.
    pub generation: i64,
    /// Whether the route was found served.
    pub ready: bool,
    /// The checks in a row that failed, this one included.
    pub failures: u32,
    /// The reason the route condition showed.
    pub reason: &'static str,
    /// The message the route condition showed.
    pub message: String,
}

/// How long before the next check is due. Zero: due now.
pub fn next(
    last: Option<&LastCheck>,
    now: Instant,
    generation: i64,
    schedule: &Schedule,
) -> Duration {
    let Some(last) = last else {
        return Duration::ZERO;
    };
    let since = now.saturating_duration_since(last.at);
    let wait = if last.generation != generation {
        schedule.min_interval()
    } else if last.ready {
        schedule.interval()
    } else {
        backoff::delay(
            last.failures,
            schedule.backoff_base(),
            schedule.backoff_max(),
        )
    };
    wait.max(schedule.min_interval()).saturating_sub(since)
}

/// Whether a check is due.
pub fn due(last: Option<&LastCheck>, now: Instant, generation: i64, schedule: &Schedule) -> bool {
    next(last, now, generation, schedule).is_zero()
}

/// The checks in a row that failed once this one is counted. A route found
/// served starts the count at zero. A failure counts one more than the last
/// check when that ran for the same generation, and one otherwise.
pub fn failures(last: Option<&LastCheck>, generation: i64, ready: bool) -> u32 {
    if ready {
        return 0;
    }
    last.filter(|last| last.generation == generation)
        .map_or(1, |last| last.failures.saturating_add(1))
}
