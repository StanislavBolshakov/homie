//! Step 6a: the active check of a publication whose route was applied.

use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use crate::api::PartState;
use crate::api::conditions::reason;
use crate::controller::context::{CheckKey, Context};
use crate::model::{Hostname, Scope};
use crate::readiness::{
    Prober, Report,
    schedule::{self, LastCheck},
};

/// No check is scheduled.
pub const NEVER: Duration = Duration::MAX;

/// What the active check of a publication came to.
#[derive(Debug)]
pub struct Checked {
    /// The state of the route condition.
    pub state: PartState,
    /// How long before the schedule allows the next check. [`NEVER`] when
    /// no check is configured.
    pub due: Duration,
}

/// Says whether the internal publication is served. Every hostname is asked,
/// in order, until one fails. Nothing is asked before the schedule allows it:
/// the last answer stands.
pub async fn internal(
    ctx: &Context,
    namespace: &str,
    name: &str,
    uid: &str,
    hostnames: &[Hostname],
    generation: i64,
) -> Checked {
    let Some(prober) = ctx.prober.as_ref() else {
        return Checked {
            state: PartState::ready(
                reason::APPLIED,
                "the route object is as desired; no active check is configured",
            ),
            due: NEVER,
        };
    };
    if hostnames.is_empty() {
        return Checked {
            state: PartState::failed(reason::FAILED, "the publication names no hostname"),
            due: NEVER,
        };
    }
    let timing = ctx.schedule();
    let key = CheckKey::new(namespace, name, uid, Scope::Internal);
    let last = ctx.last_check(&key);
    let now = Instant::now();
    let wait = schedule::next(last.as_ref(), now, generation, &timing);
    if let Some(previous) = last.as_ref().filter(|_| !wait.is_zero()) {
        return Checked {
            state: from_last(previous),
            due: wait,
        };
    }
    let (report, hostname) = first_failure(prober, hostnames, ctx.config.internal_vip).await;
    let ready = report.ready();
    let reason_code = if ready {
        reason::SERVED
    } else {
        report.reason()
    };
    let message = format!("{}: {}", hostname.as_str(), report.message());
    let failures = schedule::failures(last.as_ref(), generation, ready);
    let at = Instant::now();
    let remembered = LastCheck {
        at,
        generation,
        ready,
        failures,
        reason: reason_code,
        message: message.clone(),
    };
    let due = schedule::next(Some(&remembered), at, generation, &timing);
    ctx.remember(key, remembered);
    let state = if ready {
        PartState::ready(reason_code, message)
    } else {
        PartState::failed(reason_code, message)
    };
    Checked { state, due }
}

/// The last answer of the check, as the condition shows it.
fn from_last(last: &LastCheck) -> PartState {
    if last.ready {
        PartState::ready(last.reason, last.message.clone())
    } else {
        PartState::failed(last.reason, last.message.clone())
    }
}

/// Asks every hostname until one fails: its answer is the one reported.
async fn first_failure<'a>(
    prober: &Prober,
    hostnames: &'a [Hostname],
    expected: Ipv4Addr,
) -> (Report, &'a Hostname) {
    let mut answered = None;
    for hostname in hostnames {
        let report = prober.check(hostname, expected).await;
        if !report.ready() {
            return (report, hostname);
        }
        answered = Some((report, hostname));
    }
    answered.expect("the caller checked that there is a hostname")
}
