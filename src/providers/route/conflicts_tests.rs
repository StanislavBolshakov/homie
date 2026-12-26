//! The hostnames of ours that a foreign route claims: on which entry point,
//! and what claims nothing.

use serde_json::{Value, json};

use crate::model::{Hostname, Scope};
use crate::providers::route::conflicts::claimed_by_foreign;
use crate::renderer::{LABEL_MANAGED_BY, LABEL_SCOPE, MANAGED_BY};

const HOST: &str = "git.example.com";

fn mine(names: &[&str]) -> Vec<Hostname> {
    names
        .iter()
        .map(|hostname| Hostname::parse(hostname).unwrap())
        .collect()
}

/// A route: `entry_points` absent binds every entry point.
fn route(entry_points: Option<Vec<&str>>, r#match: &str, ours: bool) -> Value {
    let mut spec = json!({ "routes": [{ "kind": "Rule", "match": r#match }] });
    if let Some(entry_points) = entry_points {
        spec["entryPoints"] = json!(entry_points);
    }
    let mut route = json!({ "apiVersion": "traefik.io/v1alpha1", "kind": "IngressRoute", "metadata": { "name": "x" }, "spec": spec });
    if ours {
        route["metadata"]["labels"] =
            json!({ LABEL_MANAGED_BY: MANAGED_BY, LABEL_SCOPE: Scope::Internal.as_str() });
    }
    route
}

fn claimed(entry_point: &str, routes: &[Value]) -> Vec<String> {
    claimed_by_foreign(&mine(&[HOST, "ci.example.com"]), entry_point, routes)
        .into_iter()
        .map(|hostname| hostname.as_str().to_owned())
        .collect()
}

#[test]
fn a_foreign_route_on_our_entry_point_claims_our_hostname() {
    let foreign = route(Some(vec!["private"]), "Host(`git.example.com`)", false);
    assert_eq!(claimed("private", &[foreign]), [HOST]);
    let foreign = route(
        Some(vec!["private"]),
        "Host(`ci.example.com`) && Host(`git.example.com`)",
        false,
    );
    assert_eq!(claimed("private", &[foreign]), [HOST, "ci.example.com"]);
}

#[test]
fn a_route_on_another_entry_point_claims_nothing() {
    let foreign = route(Some(vec!["public"]), "Host(`git.example.com`)", false);
    assert!(claimed("private", &[foreign]).is_empty());
    let foreign = route(
        Some(vec!["private", "public"]),
        "Host(`git.example.com`)",
        false,
    );
    assert_eq!(claimed("public", &[foreign]), [HOST]);
}

#[test]
fn a_route_without_entry_points_binds_them_all() {
    assert_eq!(
        claimed("private", &[route(None, "Host(`git.example.com`)", false)]),
        [HOST]
    );
    assert_eq!(
        claimed(
            "private",
            &[route(Some(vec![]), "Host(`git.example.com`)", false)]
        ),
        [HOST]
    );
}

#[test]
fn our_own_routes_are_not_foreign() {
    let ours = route(Some(vec!["private"]), "Host(`git.example.com`)", true);
    assert!(claimed("private", &[ours]).is_empty());
}

#[test]
fn a_foreign_route_that_is_being_deleted_still_claims() {
    // Until it is gone it answers, and the rules are not evaluated: the
    // name stays blocked.
    let mut leaving = route(Some(vec!["private"]), "Host(`git.example.com`)", false);
    leaving["metadata"]["deletionTimestamp"] = serde_json::json!("2026-01-02T00:00:00Z");
    assert_eq!(claimed("private", &[leaving]), [HOST]);
}

#[test]
fn a_wildcard_or_a_regexp_claims_nothing_we_can_name() {
    assert!(
        claimed(
            "private",
            &[route(Some(vec!["private"]), "Host(`*.example.com`)", false)]
        )
        .is_empty()
    );
    assert!(
        claimed(
            "private",
            &[route(
                Some(vec!["private"]),
                "HostRegexp(`example.com`)",
                false
            )]
        )
        .is_empty()
    );
    // The catch-all `*` is a wildcard too.
    assert!(
        claimed(
            "private",
            &[route(Some(vec!["private"]), "Host(`*`)", false)]
        )
        .is_empty()
    );
}

#[test]
fn a_foreign_rule_in_another_spelling_still_claims() {
    // Traefik matches the host whatever the case of the matcher name, with
    // spaces between its tokens, and without the last dot. The conflict is
    // the same conflict.
    let foreign = route(Some(vec!["private"]), "host (`git.example.com.`)", false);
    assert_eq!(claimed("private", &[foreign]), [HOST]);
    // A value may be written in double quotes: it is the other string
    // literal of Go, and Traefik matches the host all the same.
    let foreign = route(Some(vec!["private"]), "Host(\"git.example.com\")", false);
    assert_eq!(claimed("private", &[foreign]), [HOST]);
}

#[test]
fn without_routes_nothing_is_claimed() {
    assert!(claimed("private", &[]).is_empty());
    assert!(
        claimed(
            "private",
            &[json!({ "metadata": { "name": "half-written" } })]
        )
        .is_empty()
    );
}
