//! The routes of `spec.routes` in the status: one line each, and what they
//! come to for the route condition.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;

use crate::api::conditions::{self, PartState, Parts, reason};
use crate::api::conditions_tests::route_status;
use crate::api::{ExposureStatus, Protocol};

fn time(text: &str) -> Time {
    serde_json::from_value(serde_json::json!(text)).expect("a time of the API server")
}

#[test]
fn a_route_that_is_gone_from_the_status_is_gone_from_the_object() {
    // The merge patch names the list of the routes even when it is empty: a
    // route taken out of the spec loses its line.
    let parts = Parts::nothing_requested();
    let before = conditions::status(
        3,
        &parts,
        Vec::new(),
        vec![route_status("ssh", Protocol::Tcp, 22, true, "Connected")],
        None,
        time("2026-01-01T00:00:00Z"),
    );
    let after = conditions::status(
        4,
        &parts,
        Vec::new(),
        Vec::new(),
        Some(&before),
        time("2026-01-01T00:00:00Z"),
    );
    assert!(after.routes.is_empty());
    assert!(!conditions::unchanged(&after, Some(&before)));
}

#[test]
fn a_line_of_a_route_is_written_with_every_field() {
    let parts = Parts::nothing_requested();
    let status = conditions::status(
        1,
        &parts,
        Vec::new(),
        vec![
            route_status("web", Protocol::Https, 443, true, "Served"),
            route_status("ssh", Protocol::Tcp, 22, false, "NoReadyEndpoints"),
        ],
        None,
        time("2026-01-01T00:00:00Z"),
    );
    let json = serde_json::to_value(&status).expect("the status serializes");
    assert_eq!(
        json["routes"][1],
        serde_json::json!({
            "name": "ssh",
            "protocol": "TCP",
            "port": 22,
            "ready": false,
            "reason": "NoReadyEndpoints",
            "message": "what was found",
        })
    );
    // The protocol is spelled as the spec spells it.
    assert_eq!(json["routes"][0]["protocol"], serde_json::json!("HTTPS"));
}

#[test]
fn the_routes_come_to_one_state_for_the_route_condition() {
    // The first route that is not delivered says why; when every one is
    // delivered, the first says what it found.
    let empty = conditions::routes(&[]);
    assert_eq!(
        empty,
        PartState::failed(reason::FAILED, "the spec lists no route")
    );
    let web = PartState::ready(
        "Connected",
        "git.example.com: the entry point accepts a connection on port 22",
    );
    let ssh = PartState::ready(
        reason::SERVED,
        "git.example.com: the route answers with status 200",
    );
    let all = conditions::routes(&[web.clone(), ssh.clone()]);
    assert_eq!(
        all,
        PartState::ready(
            reason::ALL_READY,
            "every route is ready: git.example.com: the entry point accepts a connection on port 22"
        )
    );
    let conflict = PartState::failed(
        reason::PORT_CONFLICT,
        "port 22 is published by the older Exposure git/other, route ssh",
    );
    assert_eq!(
        conditions::routes(&[web, conflict.clone()]),
        conflict,
        "the route that is not delivered says why, in its turn"
    );
    // A state that is not a failure is degraded all the same.
    let unconfigured = PartState::NotConfigured("no entry point serves TCP port 2222".to_owned());
    assert_eq!(
        conditions::routes(&[unconfigured]),
        PartState::failed(
            reason::NOT_CONFIGURED,
            "no entry point serves TCP port 2222"
        )
    );
}

#[test]
fn a_status_without_routes_leaves_the_field_out() {
    // An Exposure of any other shape has no lines, and the JSON of its
    // status says nothing of routes: the objects of before are as they were.
    let status = ExposureStatus::default();
    let json = serde_json::to_value(&status).expect("the status serializes");
    assert!(json.get("routes").is_none());
}
