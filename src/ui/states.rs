//! The state of an Exposure, of one of its routes and of one of its
//! conditions, as the pages name it. Pure: a function of the status alone,
//! the one source of what is ready, degraded, not ready yet, off, and not
//! known yet.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;
use serde::Serialize;

use crate::api::ExposureStatus;
use crate::api::conditions::reason;

/// The kind of the condition that says an Exposure is ready.
const READY: &str = "Ready";
/// The kind of the condition that says an Exposure is degraded.
const DEGRADED: &str = "Degraded";

/// The state of an Exposure, of a route or of one of its conditions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Ready,
    Degraded,
    Pending,
    Disabled,
    Unknown,
}

/// The state of an Exposure from its status: not known yet while there is
/// no status or no `Ready` in it; degraded when `Degraded` says so; ready
/// when `Ready` does; off when `Ready` is not met for a reason that is no
/// failure; not ready yet otherwise.
pub fn exposure(status: Option<&ExposureStatus>) -> State {
    let Some(status) = status else {
        return State::Unknown;
    };
    if said(status, DEGRADED).is_some_and(|degraded| degraded.status == "True") {
        return State::Degraded;
    }
    let Some(ready) = said(status, READY) else {
        return State::Unknown;
    };
    match (ready.status.as_str(), ready.reason.as_str()) {
        ("True", _) => State::Ready,
        (_, reason::DISABLED | reason::NOT_CONFIGURED) => State::Disabled,
        _ => State::Pending,
    }
}

/// The state of a condition: ready when it is met; `Degraded` says
/// degraded, or off when it is not met; any other that is not met for what
/// is not asked for, or not its provider's to do, is off; the rest takes the
/// state of its Exposure, degraded or pending.
pub fn condition(condition: &Condition, of: State) -> State {
    if condition.type_ == DEGRADED {
        return if condition.status == "True" {
            State::Degraded
        } else {
            State::Disabled
        };
    }
    match (condition.status.as_str(), condition.reason.as_str()) {
        ("True", _) => State::Ready,
        (_, reason::DISABLED | reason::PROVIDER_OFF | reason::NOT_CONFIGURED) => State::Disabled,
        _ if of == State::Degraded => State::Degraded,
        _ => State::Pending,
    }
}

/// The state of a route that is not delivered: what is not asked for, or
/// not its provider's to do, is off; the rest is degraded.
pub fn route(reason: &str) -> State {
    match reason {
        reason::DISABLED | reason::PROVIDER_OFF | reason::NOT_APPLICABLE => State::Disabled,
        _ => State::Degraded,
    }
}

/// The condition of a kind in a status.
fn said<'a>(status: &'a ExposureStatus, kind: &str) -> Option<&'a Condition> {
    status
        .conditions
        .iter()
        .find(|condition| condition.type_ == kind)
}
