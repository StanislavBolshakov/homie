use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};
use k8s_openapi::jiff::Timestamp;

use crate::api::ExposureStatus;
use crate::api::conditions::reason;
use crate::ui::states::{self, State};

fn condition(kind: &str, status: &str, reason: &str) -> Condition {
    Condition {
        type_: kind.to_owned(),
        status: status.to_owned(),
        reason: reason.to_owned(),
        message: String::new(),
        last_transition_time: Time(Timestamp::from_second(1).expect("a timestamp")),
        observed_generation: None,
    }
}

/// A status of these conditions alone.
fn said(conditions: Vec<Condition>) -> ExposureStatus {
    ExposureStatus {
        conditions,
        ..ExposureStatus::default()
    }
}

#[test]
fn an_exposure_is_what_its_status_says() {
    // No status, or no `Ready` in it: nothing is known yet.
    assert_eq!(states::exposure(None), State::Unknown);
    let bare = said(Vec::new());
    assert_eq!(states::exposure(Some(&bare)), State::Unknown);
    let degraded_only = said(vec![condition("Degraded", "False", reason::NOT_DEGRADED)]);
    assert_eq!(states::exposure(Some(&degraded_only)), State::Unknown);

    // Degraded when `Degraded` says so, whatever `Ready` says.
    for ready in [("True", reason::ALL_READY), ("False", reason::FAILED)] {
        let status = said(vec![
            condition("Ready", ready.0, ready.1),
            condition("Degraded", "True", reason::FAILED),
        ]);
        assert_eq!(states::exposure(Some(&status)), State::Degraded);
    }

    // Ready when `Ready` does and `Degraded` does not.
    let status = said(vec![
        condition("Ready", "True", reason::ALL_READY),
        condition("Degraded", "False", reason::NOT_DEGRADED),
    ]);
    assert_eq!(states::exposure(Some(&status)), State::Ready);

    // Off when `Ready` is not met for a reason that is no failure.
    for why in [reason::DISABLED, reason::NOT_CONFIGURED] {
        let status = said(vec![
            condition("Ready", "False", why),
            condition("Degraded", "False", reason::NOT_DEGRADED),
        ]);
        assert_eq!(states::exposure(Some(&status)), State::Disabled, "{why}");
    }

    // Not ready yet when `Ready` is not met for any other reason.
    for why in [
        reason::ROUTE_NOT_READY,
        reason::SERVICE_NOT_FOUND,
        reason::FAILED,
    ] {
        let status = said(vec![condition("Ready", "False", why)]);
        assert_eq!(states::exposure(Some(&status)), State::Pending, "{why}");
    }
}

#[test]
fn a_condition_is_ready_off_or_what_its_exposure_is() {
    let every = [
        State::Ready,
        State::Degraded,
        State::Pending,
        State::Disabled,
    ];

    // Met: ready, on an Exposure of any state; `Degraded` met says degraded.
    for of in every {
        for kind in [
            "Ready",
            "InternalRouteReady",
            "CoreDNSReady",
            "MikroTikReady",
        ] {
            let met = condition(kind, "True", reason::SERVED);
            assert_eq!(
                states::condition(&met, of),
                State::Ready,
                "{kind} on {of:?}"
            );
        }
        let met = condition("Degraded", "True", reason::FAILED);
        assert_eq!(states::condition(&met, of), State::Degraded, "on {of:?}");
    }

    // `Degraded` not met is off.
    let unmet = condition("Degraded", "False", reason::NOT_DEGRADED);
    assert_eq!(states::condition(&unmet, State::Degraded), State::Disabled);

    // Not met for what is not asked for, or not its provider's to do: off.
    for why in [
        reason::DISABLED,
        reason::PROVIDER_OFF,
        reason::NOT_CONFIGURED,
    ] {
        for of in [State::Pending, State::Degraded] {
            let unmet = condition("CoreDNSReady", "False", why);
            assert_eq!(
                states::condition(&unmet, of),
                State::Disabled,
                "{why} on {of:?}"
            );
        }
    }

    // Not met for any other reason: what its Exposure is, degraded or not
    // ready yet.
    for of in every {
        let unmet = condition("ExternalRouteReady", "False", reason::EXTERNAL_UNAVAILABLE);
        let expected = if of == State::Degraded {
            State::Degraded
        } else {
            State::Pending
        };
        assert_eq!(states::condition(&unmet, of), expected, "on {of:?}");
    }
}

#[test]
fn a_route_not_delivered_is_off_or_degraded_by_its_reason() {
    for why in [
        reason::DISABLED,
        reason::PROVIDER_OFF,
        reason::NOT_APPLICABLE,
    ] {
        assert_eq!(states::route(why), State::Disabled, "{why}");
    }
    for why in [
        reason::ROUTE_NOT_READY,
        reason::SERVICE_NOT_FOUND,
        reason::FAILED,
    ] {
        assert_eq!(states::route(why), State::Degraded, "{why}");
    }
}

#[test]
fn a_state_is_written_as_the_pages_read_it() {
    for (state, word) in [
        (State::Ready, "ready"),
        (State::Degraded, "degraded"),
        (State::Pending, "pending"),
        (State::Disabled, "disabled"),
        (State::Unknown, "unknown"),
    ] {
        assert_eq!(serde_json::to_value(state).expect("plain data"), word);
    }
}
