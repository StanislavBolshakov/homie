//! The endpoints of a TCP route: how many are ready.

use k8s_openapi::api::discovery::v1::EndpointSlice;
use serde_json::json;

use crate::readiness::endpoints::{EndpointFailure, counted, ready};

fn slices(value: serde_json::Value) -> Vec<EndpointSlice> {
    value
        .as_array()
        .expect("a list of slices")
        .iter()
        .map(|slice| serde_json::from_value(slice.clone()).expect("an EndpointSlice"))
        .collect()
}

/// One slice with one endpoint, whose `ready` is as given: absent, `true`
/// or `false`.
fn slice(ready: Option<bool>) -> serde_json::Value {
    let mut conditions = json!({});
    if let Some(ready) = ready {
        conditions["ready"] = json!(ready);
    }
    json!({
        "apiVersion": "discovery.k8s.io/v1",
        "kind": "EndpointSlice",
        "metadata": { "name": "forgejo-ssh-abc", "namespace": "git" },
        "addressType": "IPv4",
        "endpoints": [{ "addresses": ["192.0.2.1"], "conditions": conditions }],
    })
}

#[test]
fn no_slice_is_no_endpoint() {
    let found = ready(&[], "git", "forgejo-ssh");
    assert_eq!(
        found,
        Err(EndpointFailure::None {
            namespace: "git".to_owned(),
            service: "forgejo-ssh".to_owned(),
        })
    );
}

#[test]
fn an_endpoint_without_a_condition_is_ready() {
    let found = ready(&slices(json!([slice(None)])), "git", "forgejo-ssh");
    assert_eq!(found, Ok(1));
    assert_eq!(counted(&slices(json!([slice(None)]))), (1, 1));
}

#[test]
fn an_endpoint_that_is_ready_counts() {
    assert_eq!(counted(&slices(json!([slice(Some(true))]))), (1, 1));
}

#[test]
fn an_endpoint_that_is_not_ready_is_left_out() {
    let list = slices(json!([slice(Some(true)), slice(Some(false))]));
    assert_eq!(counted(&list), (2, 1));
    assert_eq!(ready(&list, "git", "forgejo-ssh"), Ok(1));
}

#[test]
fn not_one_ready_is_not_ready() {
    let list = slices(json!([slice(Some(false)), slice(Some(false))]));
    assert_eq!(counted(&list), (2, 0));
    assert_eq!(
        ready(&list, "git", "forgejo-ssh"),
        Err(EndpointFailure::NotReady {
            namespace: "git".to_owned(),
            service: "forgejo-ssh".to_owned(),
            total: 2,
        })
    );
}

#[test]
fn the_slices_are_counted_across_the_service() {
    let mut other = slice(Some(false));
    other["metadata"]["name"] = json!("forgejo-ssh-def");
    let list = slices(json!([slice(Some(true)), other]));
    assert_eq!(counted(&list), (2, 1));
}

#[test]
fn an_endpoint_with_empty_conditions_is_ready() {
    let mut bare = slice(None);
    bare["endpoints"][0]["conditions"] = json!({});
    assert_eq!(counted(&slices(json!([bare]))), (1, 1));
}
