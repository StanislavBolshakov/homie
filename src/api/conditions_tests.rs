use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};
use kube::Resource;

use crate::api::conditions::{self, PartState, Parts, reason};
use crate::api::{
    Exposure, ExposureSpec, ExposureStatus, Protocol, Publication, PublishedName, RouteStatus,
    ServiceRef, SpecHostname,
};

fn time(text: &str) -> Time {
    serde_json::from_value(serde_json::json!(text)).expect("a time of the API server")
}

fn condition(text: &str, status: &str, at: &str) -> Condition {
    Condition {
        type_: text.to_owned(),
        status: status.to_owned(),
        reason: "Whatever".to_owned(),
        message: String::new(),
        last_transition_time: time(at),
        observed_generation: None,
    }
}

fn served() -> PartState {
    PartState::ready(reason::SERVED, "git.example.com: 200 OK")
}

fn condition_of<'a>(conditions: &'a [Condition], kind: &str) -> &'a Condition {
    conditions
        .iter()
        .find(|condition| condition.type_ == kind)
        .expect("the condition is there")
}

#[test]
fn nothing_requested_is_disabled_and_not_degraded() {
    let parts = Parts::nothing_requested();
    let built = conditions::conditions(&parts, &[], time("2026-01-01T00:00:00Z"));
    assert_eq!(built.len(), 7);
    for kind in [
        "InternalRouteReady",
        "ExternalRouteReady",
        "CoreDNSReady",
        "MikroTikReady",
        "ExternalDNSReady",
    ] {
        let condition = condition_of(&built, kind);
        assert_eq!(
            (condition.status.as_str(), condition.reason.as_str()),
            ("False", "Disabled")
        );
    }
    let ready = condition_of(&built, "Ready");
    assert_eq!(
        (ready.status.as_str(), ready.reason.as_str()),
        ("False", "Failed")
    );
    let degraded = condition_of(&built, "Degraded");
    assert_eq!(
        (degraded.status.as_str(), degraded.reason.as_str()),
        ("False", "NotDegraded")
    );
    assert!(!conditions::degraded(&parts));
}

#[test]
fn a_served_route_makes_the_exposure_ready() {
    let mut parts = Parts::nothing_requested();
    parts.internal_route = served();
    let built = conditions::conditions(&parts, &[], time("2026-01-01T00:00:00Z"));
    assert_eq!(condition_of(&built, "InternalRouteReady").status, "True");
    assert_eq!(condition_of(&built, "InternalRouteReady").reason, "Served");
    let ready = condition_of(&built, "Ready");
    assert_eq!(
        (ready.status.as_str(), ready.reason.as_str()),
        ("True", "AllReady")
    );
    assert_eq!(condition_of(&built, "Degraded").status, "False");
}

#[test]
fn the_first_undelivered_part_speaks_for_ready_and_degraded() {
    let mut parts = Parts::nothing_requested();
    parts.internal_route = served();
    parts.coredns = PartState::NotConfigured("no CoreDNS provider".to_owned());
    parts.mikrotik = PartState::failed(reason::HOSTNAME_CONFLICT, "taken");
    let built = conditions::conditions(&parts, &[], time("2026-01-01T00:00:00Z"));
    let ready = condition_of(&built, "Ready");
    assert_eq!(
        (
            ready.status.as_str(),
            ready.reason.as_str(),
            ready.message.as_str()
        ),
        ("False", "NotConfigured", "no CoreDNS provider")
    );
    let degraded = condition_of(&built, "Degraded");
    assert_eq!(
        (degraded.status.as_str(), degraded.reason.as_str()),
        ("True", "NotConfigured")
    );
    assert!(conditions::degraded(&parts));
}

#[test]
fn a_part_whose_provider_is_off_counts_for_neither_ready_nor_degraded() {
    let mut parts = Parts::nothing_requested();
    parts.internal_route = served();
    parts.coredns = PartState::ready(reason::APPLIED, "1 hostname has its records");
    parts.mikrotik = PartState::off("no MikroTik provider is configured");
    let built = conditions::conditions(&parts, &[], time("2026-01-01T00:00:00Z"));
    let mikrotik = condition_of(&built, "MikroTikReady");
    assert_eq!(
        (
            mikrotik.status.as_str(),
            mikrotik.reason.as_str(),
            mikrotik.message.as_str()
        ),
        ("False", "ProviderOff", "no MikroTik provider is configured")
    );
    let ready = condition_of(&built, "Ready");
    assert_eq!(
        (ready.status.as_str(), ready.reason.as_str()),
        ("True", "AllReady")
    );
    assert_eq!(condition_of(&built, "Degraded").status, "False");
    assert!(!conditions::degraded(&parts));
}

#[test]
fn an_off_provider_hides_neither_a_failure_nor_a_missing_one() {
    let mut parts = Parts::nothing_requested();
    parts.internal_route = served();
    parts.coredns = PartState::off("off");
    // The other provider fails: that is what `Degraded` says, not the one that is off.
    parts.mikrotik = PartState::failed(reason::FAILED, "the router is down");
    let built = conditions::conditions(&parts, &[], time("2026-01-01T00:00:00Z"));
    let ready = condition_of(&built, "Ready");
    assert_eq!(
        (ready.status.as_str(), ready.reason.as_str()),
        ("False", "Failed")
    );
    let degraded = condition_of(&built, "Degraded");
    assert_eq!(
        (degraded.status.as_str(), degraded.reason.as_str()),
        ("True", "Failed")
    );

    // No provider is on for a part that is asked for: an error, not a state.
    parts.coredns = PartState::NotConfigured("no DNS provider".to_owned());
    parts.mikrotik = PartState::NotConfigured("no DNS provider".to_owned());
    let built = conditions::conditions(&parts, &[], time("2026-01-01T00:00:00Z"));
    assert_eq!(
        condition_of(&built, "Degraded").reason,
        reason::NOT_CONFIGURED
    );
    assert_eq!(condition_of(&built, "Ready").status, "False");
}

#[test]
fn the_transition_time_is_kept_while_the_status_is_the_same() {
    let mut parts = Parts::nothing_requested();
    parts.internal_route = served();
    let previous = vec![
        condition("InternalRouteReady", "True", "2026-01-01T00:00:00Z"),
        condition("Ready", "False", "2026-01-01T00:00:00Z"),
    ];
    let built = conditions::conditions(&parts, &previous, time("2026-02-02T00:00:00Z"));
    assert_eq!(
        condition_of(&built, "InternalRouteReady").last_transition_time,
        time("2026-01-01T00:00:00Z")
    );
    assert_eq!(
        condition_of(&built, "Ready").last_transition_time,
        time("2026-02-02T00:00:00Z")
    );
    assert_eq!(
        condition_of(&built, "Degraded").last_transition_time,
        time("2026-02-02T00:00:00Z")
    );
}

#[test]
fn a_new_reason_or_message_alone_keeps_the_time() {
    // The status is what the time follows: a route that goes on serving says
    // so from the day it started to serve.
    let mut parts = Parts::nothing_requested();
    parts.internal_route = served();
    let mut previous = condition("InternalRouteReady", "True", "2026-01-01T00:00:00Z");
    previous.reason = reason::APPLIED.to_owned();
    previous.message = "the object is as desired".to_owned();
    let built = conditions::conditions(&parts, &[previous], time("2026-02-02T00:00:00Z"));
    let internal = condition_of(&built, "InternalRouteReady");
    assert_eq!(internal.reason, reason::SERVED);
    assert_eq!(internal.last_transition_time, time("2026-01-01T00:00:00Z"));
}

#[test]
fn the_time_is_taken_whatever_the_order_of_the_status_before() {
    // The status on the object lists the conditions as it was given them; the
    // lookup goes by the type, not by the place.
    let mut parts = Parts::nothing_requested();
    parts.internal_route = served();
    let previous = vec![
        condition("Degraded", "False", "2026-01-03T00:00:00Z"),
        condition("InternalRouteReady", "False", "2026-01-02T00:00:00Z"),
        condition("InternalRouteReady", "True", "2026-01-01T00:00:00Z"),
    ];
    let built = conditions::conditions(&parts, &previous, time("2026-02-02T00:00:00Z"));
    let internal = condition_of(&built, "InternalRouteReady");
    assert_eq!(internal.status, "True");
    assert_eq!(internal.last_transition_time, time("2026-01-01T00:00:00Z"));
}

#[test]
fn messages_are_cut_to_what_a_condition_may_hold() {
    let mut parts = Parts::nothing_requested();
    parts.internal_route = PartState::failed(reason::FAILED, "x".repeat(3000));
    let built = conditions::conditions(&parts, &[], time("2026-01-01T00:00:00Z"));
    let message = &condition_of(&built, "InternalRouteReady").message;
    assert_eq!(message.chars().count(), 1024);
}

#[test]
fn a_part_that_is_not_applicable_counts_for_neither_ready_nor_degraded() {
    // An Exposure that names an address, under no zone of any provider that
    // is on: the route and both providers say `NotApplicable`, the other
    // parts are `Disabled`. Nothing is requested, and no part is degraded.
    let mut parts = Parts::nothing_requested();
    let nowhere = |part: &mut PartState| {
        *part = PartState::NotApplicable("the name is under no zone".to_owned());
    };
    nowhere(&mut parts.internal_route);
    nowhere(&mut parts.coredns);
    nowhere(&mut parts.mikrotik);
    let ready = conditions::ready(&parts);
    assert!(
        matches!(
            ready,
            PartState::Failed {
                reason: reason::FAILED,
                ..
            }
        ),
        "`Ready` is `False` with `Failed` when nothing is requested"
    );
    assert!(!conditions::degraded(&parts));
    let built = conditions::conditions(&parts, &[], time("2026-01-01T00:00:00Z"));
    assert_eq!(
        condition_of(&built, "InternalRouteReady").reason,
        reason::NOT_APPLICABLE
    );
    assert_eq!(condition_of(&built, "Degraded").status, "False");
    assert_eq!(
        condition_of(&built, "Degraded").reason,
        reason::NOT_DEGRADED
    );

    // One part asked for and undelivered: `Ready` carries its reason.
    parts.coredns = PartState::NotConfigured("no DNS provider".to_owned());
    let ready = conditions::ready(&parts);
    assert!(matches!(
        ready,
        PartState::Failed {
            reason: reason::NOT_CONFIGURED,
            ..
        }
    ));
    assert!(conditions::degraded(&parts));
}

#[test]
fn the_columns_of_every_state_of_a_part() {
    // `Enabled` says that the spec asks for the publication. `Disabled` and
    // `Off` do not ask for it; `NotApplicable` does: an Exposure that names
    // an address shows `INTERNAL = Enabled` all the same.
    let column_of = |part: PartState| {
        let mut parts = Parts::nothing_requested();
        parts.internal_route = part;
        conditions::status(
            1,
            &parts,
            Vec::new(),
            Vec::new(),
            None,
            time("2026-01-01T00:00:00Z"),
        )
        .internal
        .unwrap_or_default()
    };
    assert_eq!(column_of(PartState::Disabled), "Disabled");
    assert_eq!(column_of(PartState::off("no provider")), "Disabled");
    assert_eq!(
        column_of(PartState::NotApplicable(
            "the Exposure names an address: no route".to_owned()
        )),
        "Enabled"
    );
    assert_eq!(
        column_of(PartState::NotConfigured("none".to_owned())),
        "Enabled"
    );
    assert_eq!(column_of(served()), "Enabled");
    assert_eq!(
        column_of(PartState::failed(reason::FAILED, "down")),
        "Enabled"
    );
}

#[test]
fn the_columns_say_whether_a_publication_is_enabled() {
    let mut parts = Parts::nothing_requested();
    parts.internal_route = served();
    let status = conditions::status(
        7,
        &parts,
        Vec::new(),
        Vec::new(),
        None,
        time("2026-01-01T00:00:00Z"),
    );
    assert_eq!(status.observed_generation, Some(7));
    assert_eq!(status.internal.as_deref(), Some("Enabled"));
    assert_eq!(status.external.as_deref(), Some("Disabled"));
    assert!(status.published.is_empty());
}

#[test]
fn what_the_pass_found_is_what_the_status_publishes() {
    let name = PublishedName {
        scope: "Internal".to_owned(),
        hostname: "git.example.com".to_owned(),
    };
    let previous = ExposureStatus {
        observed_generation: Some(6),
        internal: None,
        external: None,
        published: vec![name.clone()],
        routes: Vec::new(),
        conditions: Vec::new(),
    };
    // The pass says the records are there.
    let status = conditions::status(
        7,
        &Parts::nothing_requested(),
        vec![name.clone()],
        Vec::new(),
        Some(&previous),
        time("2026-01-01T00:00:00Z"),
    );
    assert_eq!(status.published, vec![name]);
    assert_eq!(status.observed_generation, Some(7));
    // The pass says they are gone: the status of the pass before does not keep them.
    let status = conditions::status(
        8,
        &Parts::nothing_requested(),
        Vec::new(),
        Vec::new(),
        Some(&previous),
        time("2026-01-01T00:00:00Z"),
    );
    assert!(status.published.is_empty());
}

#[test]
fn a_status_round_trips_through_json_as_it_was_written() {
    // What the controller writes with the status patch is what it reads
    // back: a status compared with the one of the pass before must say
    // `unchanged` for the same content. The lines of the routes too.
    let mut parts = Parts::nothing_requested();
    parts.internal_route = served();
    parts.coredns = PartState::NotApplicable("under no zone".to_owned());
    let written = conditions::status(
        4,
        &parts,
        vec![PublishedName {
            scope: "Internal".to_owned(),
            hostname: "git.example.com".to_owned(),
        }],
        vec![route_status("ssh", Protocol::Tcp, 22, true, "Connected")],
        None,
        time("2026-01-01T00:00:00Z"),
    );
    assert_eq!(written.conditions.len(), 7);
    let json = serde_json::to_value(&written).expect("the status serializes");
    let read: ExposureStatus =
        serde_json::from_value(json).expect("the status of the cluster reads back");
    assert_eq!(read, written);
    assert!(conditions::unchanged(&written, Some(&read)));
}

/// The line of one route in the status, as the controller writes it.
pub(crate) fn route_status(
    name: &str,
    protocol: Protocol,
    port: i32,
    ready: bool,
    reason_code: &str,
) -> RouteStatus {
    RouteStatus {
        name: name.to_owned(),
        protocol,
        port,
        ready,
        reason: reason_code.to_owned(),
        message: "what was found".to_owned(),
    }
}

#[test]
fn unchanged_tells_whether_a_patch_is_needed() {
    let parts = Parts::nothing_requested();
    let status = conditions::status(
        1,
        &parts,
        Vec::new(),
        Vec::new(),
        None,
        time("2026-01-01T00:00:00Z"),
    );
    assert!(!conditions::unchanged(&status, None));
    assert!(conditions::unchanged(&status, Some(&status)));
    let next = conditions::status(
        2,
        &parts,
        Vec::new(),
        Vec::new(),
        Some(&status),
        time("2026-01-01T00:00:00Z"),
    );
    assert!(!conditions::unchanged(&next, Some(&status)));
}

#[test]
fn the_reasons_are_stable_names() {
    assert_eq!(reason::DISABLED, "Disabled");
    assert_eq!(reason::NOT_APPLICABLE, "NotApplicable");
    assert_eq!(reason::NOT_CONFIGURED, "NotConfigured");
    assert_eq!(reason::SERVICE_NOT_FOUND, "ServiceNotFound");
    assert_eq!(reason::PORT_NOT_FOUND, "PortNotFound");
    assert_eq!(reason::HOSTNAME_CONFLICT, "HostnameConflict");
    assert_eq!(reason::OBJECT_NAME_CONFLICT, "ObjectNameConflict");
    assert_eq!(reason::EXTERNAL_UNAVAILABLE, "ExternalUnavailable");
    assert_eq!(reason::ROUTE_NOT_READY, "RouteNotReady");
    assert_eq!(reason::ZONE_NOT_MANAGED, "ZoneNotManaged");
    assert_eq!(reason::CONFLICTING_RECORD, "ConflictingRecord");
    assert_eq!(reason::AUTHENTICATION_FAILED, "AuthenticationFailed");
    assert_eq!(reason::PERMISSION_DENIED, "PermissionDenied");
    assert_eq!(reason::FAILED, "Failed");
    assert_eq!(reason::SERVED, "Served");
    assert_eq!(reason::APPLIED, "Applied");
    assert_eq!(reason::ALL_READY, "AllReady");
    assert_eq!(reason::NOT_DEGRADED, "NotDegraded");
}

/// The default object: what a controller sees before any status was written.
#[test]
fn a_new_object_has_no_status_and_no_condition() {
    let mut exposure = Exposure::new(
        "git",
        ExposureSpec {
            service_ref: Some(ServiceRef {
                name: "forgejo".to_owned(),
                port: 3000,
            }),
            address: None,
            addresses: None,
            routes: None,
            internal: Publication {
                enabled: true,
                hostnames: vec![SpecHostname::new("git.example.com")],
            },
            external: Publication {
                enabled: false,
                hostnames: Vec::new(),
            },
        },
    );
    exposure.meta_mut().namespace = Some("git".to_owned());
    assert!(exposure.status.is_none());
    let parts = Parts::nothing_requested();
    let status = conditions::status(
        1,
        &parts,
        Vec::new(),
        Vec::new(),
        exposure.status.as_ref(),
        time("2026-01-01T00:00:00Z"),
    );
    assert!(!conditions::unchanged(&status, exposure.status.as_ref()));
}
