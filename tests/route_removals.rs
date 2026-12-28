//! The removal of a route: only ours, and gone is gone.
//!
//! A route that was there and went away between the read and the delete is
//! removed all the same. The delete names the object that was read, so one
//! that appeared in between is never the one that goes. A route that is not
//! ours is never deleted, and neither is a route of HOMIE that another
//! Exposure made: the object of another Exposure happens to carry the same
//! name.

mod common;

use common::fake_api::{FakeApi, Kind};
use homie::model::Owner;
use homie::providers::route::{Removed, kube};
use homie::renderer::{ANNOTATION_OWNER, LABEL_MANAGED_BY, LABEL_SCOPE, MANAGED_BY};
use serde_json::{Value, json};

/// The Exposure `git/git` of the tests.
fn owner() -> Owner {
    Owner {
        cluster: "home-1".to_owned(),
        namespace: "git".to_owned(),
        name: "git".to_owned(),
        uid: "uid-1".to_owned(),
    }
}

/// A route of HOMIE, made for an Exposure of this identity.
fn made_for(identity: &str) -> Value {
    let mut object = route("route-uid", true);
    object["metadata"]["annotations"] = json!({ ANNOTATION_OWNER: identity });
    object
}

#[tokio::test]
async fn a_route_of_homie_that_another_exposure_made_is_left_alone() {
    // Exposure `git` has a route `ssh`: its object is `git-ssh-internal`,
    // the name of the one route of Exposure `git-ssh`. Each keeps to its own.
    let api = FakeApi::start().await;
    api.put(
        Kind::Route,
        "git",
        "git-internal",
        made_for("home-1/git/other/uid-9"),
    );
    let error = kube::delete_if_ours(
        &api.client(),
        &kube::api_resource(),
        "git",
        "git-internal",
        &owner(),
    )
    .await
    .expect_err("the route of another Exposure is not ours to remove");
    assert_eq!(error.reason(), "ObjectNameConflict");
    assert!(api.get(Kind::Route, "git", "git-internal").is_some());
    assert!(api.writes(Kind::Route).is_empty());
}

#[tokio::test]
async fn a_route_of_the_predecessor_of_the_exposure_is_removed() {
    // The Exposure was created again under the same name: what the object
    // before made is adopted, and goes with it.
    let api = FakeApi::start().await;
    api.put(
        Kind::Route,
        "git",
        "git-internal",
        made_for("home-1/git/git/uid-0"),
    );
    let removed = kube::delete_if_ours(
        &api.client(),
        &kube::api_resource(),
        "git",
        "git-internal",
        &owner(),
    )
    .await
    .expect("the route of the predecessor is the Exposure's");
    assert_eq!(removed, Removed::Deleted);
}

#[tokio::test]
async fn a_route_of_another_cluster_or_namespace_is_left_alone() {
    let api = FakeApi::start().await;
    api.put(
        Kind::Route,
        "git",
        "git-internal",
        made_for("home-2/git/git/uid-1"),
    );
    let error = kube::delete_if_ours(
        &api.client(),
        &kube::api_resource(),
        "git",
        "git-internal",
        &owner(),
    )
    .await
    .expect_err("another cluster is somebody else");
    assert_eq!(error.reason(), "ObjectNameConflict");
    assert!(api.get(Kind::Route, "git", "git-internal").is_some());
}

fn route(uid: &str, ours: bool) -> Value {
    let mut route = json!({
        "apiVersion": "traefik.io/v1alpha1",
        "kind": "IngressRoute",
        "metadata": {
            "name": "git-internal",
            "namespace": "git",
            "uid": uid,
            "labels": {},
        },
    });
    if ours {
        route["metadata"]["labels"] = json!({
            LABEL_MANAGED_BY: MANAGED_BY,
            LABEL_SCOPE: "internal",
        });
    }
    route
}

#[tokio::test]
async fn a_route_that_went_away_before_the_delete_is_removed() {
    let api = FakeApi::start().await;
    api.put(Kind::Route, "git", "git-internal", route("route-uid", true));
    api.routes_vanish_on_delete(true);
    let removed = kube::delete_if_ours(
        &api.client(),
        &kube::api_resource(),
        "git",
        "git-internal",
        &owner(),
    )
    .await
    .expect("a route that is already gone is no failure");
    assert_eq!(removed, Removed::Absent);
    assert!(api.get(Kind::Route, "git", "git-internal").is_some());
}

#[tokio::test]
async fn the_delete_names_the_object_that_was_read() {
    let api = FakeApi::start().await;
    api.put(Kind::Route, "git", "git-internal", route("route-uid", true));
    let removed = kube::delete_if_ours(
        &api.client(),
        &kube::api_resource(),
        "git",
        "git-internal",
        &owner(),
    )
    .await
    .expect("the route is deleted");
    assert_eq!(removed, Removed::Deleted);
    let deletes = api
        .sent()
        .into_iter()
        .filter(|sent| sent.method == "DELETE")
        .collect::<Vec<_>>();
    assert_eq!(deletes.len(), 1);
    assert_eq!(
        deletes[0].body["preconditions"]["uid"],
        json!("route-uid"),
        "the delete must be for the object that was read, so one that took its place since is not deleted"
    );
}

#[tokio::test]
async fn a_route_that_is_not_ours_is_left_alone() {
    let api = FakeApi::start().await;
    api.put(
        Kind::Route,
        "git",
        "git-internal",
        route("route-uid", false),
    );
    let error = kube::delete_if_ours(
        &api.client(),
        &kube::api_resource(),
        "git",
        "git-internal",
        &owner(),
    )
    .await
    .expect_err("a foreign route is a conflict");
    assert_eq!(error.reason(), "ObjectNameConflict");
    assert!(!error.is_retryable());
    assert!(api.get(Kind::Route, "git", "git-internal").is_some());
    assert!(api.writes(Kind::Route).is_empty());
}

#[tokio::test]
async fn without_a_route_the_removal_finds_nothing() {
    let api = FakeApi::start().await;
    let removed = kube::delete_if_ours(
        &api.client(),
        &kube::api_resource(),
        "git",
        "git-internal",
        &owner(),
    )
    .await
    .expect("no route, no work");
    assert_eq!(removed, Removed::Absent);
    assert!(api.writes(Kind::Route).is_empty());
}

#[tokio::test]
async fn a_delete_the_api_server_refuses_is_a_failure_that_may_be_mended() {
    // A 5xx to the delete: the route is still there, and the next pass may
    // ask again.
    let api = FakeApi::start().await;
    api.put(Kind::Route, "git", "git-internal", route("route-uid", true));
    api.refuse_routes(Some(500));
    let error = kube::delete_if_ours(
        &api.client(),
        &kube::api_resource(),
        "git",
        "git-internal",
        &owner(),
    )
    .await
    .expect_err("a refused delete is a failure");
    assert!(error.is_retryable());
    assert_eq!(error.reason(), "Failed");
    assert!(api.get(Kind::Route, "git", "git-internal").is_some());
}

#[tokio::test]
async fn a_delete_the_api_server_refuses_with_a_conflict_is_tried_again() {
    // The object changed between the read and the delete: the next pass
    // reads it again, after the retry backoff and not the drift interval.
    let api = FakeApi::start().await;
    api.put(Kind::Route, "git", "git-internal", route("route-uid", true));
    api.refuse_routes(Some(409));
    let error = kube::delete_if_ours(
        &api.client(),
        &kube::api_resource(),
        "git",
        "git-internal",
        &owner(),
    )
    .await
    .expect_err("the delete was refused");
    assert!(error.is_retryable(), "{error}");
    assert_eq!(error.reason(), "Failed");
    assert!(api.get(Kind::Route, "git", "git-internal").is_some());
}
