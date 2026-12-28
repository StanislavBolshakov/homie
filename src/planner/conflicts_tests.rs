use kube::Resource;
use serde_json::json;

use crate::api::{Exposure, ExposureSpec, Publication, ServiceRef, SpecHostname};
use crate::model::{Hostname, Scope};
use crate::planner::conflicts::{claimed_by_neighbours, publication, seniority};

const HOST: &str = "git.example.com";

fn time(text: &str) -> k8s_openapi::apimachinery::pkg::apis::meta::v1::Time {
    serde_json::from_value(json!(text)).expect("a time of the API server")
}

/// An Exposure of `namespace` named `name`, created at `created`.
fn exposure(
    namespace: &str,
    name: &str,
    created: Option<&str>,
    internal: &[&str],
    external: &[&str],
) -> Exposure {
    let hostnames = |names: &[&str]| Publication {
        enabled: !names.is_empty(),
        hostnames: names
            .iter()
            .map(|hostname| SpecHostname::new(*hostname))
            .collect(),
    };
    let mut exposure = Exposure::new(
        name,
        ExposureSpec {
            service_ref: Some(ServiceRef {
                name: "forgejo".to_owned(),
                port: 3000,
            }),
            address: None,
            addresses: None,
            internal: hostnames(internal),
            external: hostnames(external),
        },
    );
    exposure.meta_mut().namespace = Some(namespace.to_owned());
    exposure.meta_mut().creation_timestamp = created.map(time);
    exposure
}

fn mine(names: &[&str]) -> Vec<Hostname> {
    names
        .iter()
        .map(|hostname| Hostname::parse(hostname).unwrap())
        .collect()
}

fn claimed(names: &[&str], scope: Scope, myself: &Exposure, others: &[&Exposure]) -> Vec<String> {
    claimed_by_neighbours(&mine(names), scope, &seniority(myself), others)
        .into_iter()
        .map(|hostname| hostname.as_str().to_owned())
        .collect()
}

#[test]
fn the_older_exposure_keeps_the_hostname() {
    let older = exposure("git", "git", Some("2026-01-01T00:00:00Z"), &[HOST], &[]);
    let younger = exposure(
        "tools",
        "git",
        Some("2026-02-01T00:00:00Z"),
        &[HOST, "ci.example.com"],
        &[],
    );
    assert_eq!(
        claimed(
            &[HOST, "ci.example.com"],
            Scope::Internal,
            &younger,
            &[&older]
        ),
        vec![HOST]
    );
    assert!(claimed(&[HOST], Scope::Internal, &older, &[&younger]).is_empty());
}

#[test]
fn an_exposure_is_not_its_own_neighbour() {
    let myself = exposure("git", "git", Some("2026-01-01T00:00:00Z"), &[HOST], &[]);
    assert!(claimed(&[HOST], Scope::Internal, &myself, &[&myself]).is_empty());
}

#[test]
fn an_exposure_that_names_an_address_claims_like_the_others() {
    // An address is records only, but ownership, seniority and conflicts
    // are those of every Exposure: the older one keeps the name.
    let mut older = exposure("git", "git", Some("2026-01-01T00:00:00Z"), &[HOST], &[]);
    older.spec.service_ref = None;
    older.spec.address = Some(crate::api::SpecAddress::new("192.0.2.10"));
    let younger = exposure(
        "tools",
        "git",
        Some("2026-02-01T00:00:00Z"),
        &[HOST, "ci.example.com"],
        &[],
    );
    assert_eq!(
        claimed(
            &[HOST, "ci.example.com"],
            Scope::Internal,
            &younger,
            &[&older]
        ),
        vec![HOST]
    );
    // And its own names claim nothing from it.
    assert!(
        claimed(&[HOST], Scope::Internal, &older, &[&older]).is_empty(),
        "an address Exposure must not claim from itself"
    );
}

#[test]
fn created_at_the_same_second_the_namespace_then_the_name_decides() {
    let at = Some("2026-01-01T00:00:00Z");
    let alpha = exposure("a", "alpha", at, &[HOST], &[]);
    let zeta = exposure("a", "zeta", at, &[HOST], &[]);
    assert_eq!(
        claimed(&[HOST], Scope::Internal, &zeta, &[&alpha]),
        vec![HOST]
    );
    assert!(claimed(&[HOST], Scope::Internal, &alpha, &[&zeta]).is_empty());
    let elsewhere = exposure("b", "alpha", at, &[HOST], &[]);
    assert_eq!(
        claimed(&[HOST], Scope::Internal, &elsewhere, &[&alpha]),
        vec![HOST]
    );
}

#[test]
fn without_a_creation_time_an_exposure_is_the_oldest() {
    let undated = exposure("git", "old", None, &[HOST], &[]);
    let dated = exposure("git", "new", Some("2020-01-01T00:00:00Z"), &[HOST], &[]);
    assert_eq!(
        claimed(&[HOST], Scope::Internal, &dated, &[&undated]),
        vec![HOST]
    );
    assert!(claimed(&[HOST], Scope::Internal, &undated, &[&dated]).is_empty());
}

#[test]
fn a_hostname_in_the_other_scope_is_no_conflict() {
    let inside = exposure("git", "inside", Some("2026-01-01T00:00:00Z"), &[HOST], &[]);
    let outside = exposure("git", "outside", Some("2026-02-01T00:00:00Z"), &[], &[HOST]);
    assert!(claimed(&[HOST], Scope::External, &outside, &[&inside]).is_empty());
    assert!(claimed(&[HOST], Scope::Internal, &inside, &[&outside]).is_empty());
}

#[test]
fn a_publication_that_is_off_claims_nothing() {
    let off = exposure("git", "off", Some("2026-01-01T00:00:00Z"), &[], &[]);
    let on = exposure("git", "on", Some("2026-02-01T00:00:00Z"), &[HOST], &[]);
    assert!(claimed(&[HOST], Scope::Internal, &on, &[&off]).is_empty());
}

#[test]
fn a_publication_that_is_off_claims_nothing_even_with_its_hostnames_listed() {
    // The schema forces a hostname only on an enabled publication, not the
    // reverse: a disabled one may still list names. Nothing is published
    // under them, so they claim nothing.
    let mut off = exposure("git", "off", Some("2026-01-01T00:00:00Z"), &[HOST], &[]);
    off.spec.internal.enabled = false;
    let on = exposure("git", "on", Some("2026-02-01T00:00:00Z"), &[HOST], &[]);
    assert!(claimed(&[HOST], Scope::Internal, &on, &[&off]).is_empty());
}

#[test]
fn the_publication_of_a_scope_is_its_own_only_when_enabled() {
    let exposure = exposure("git", "git", None, &[HOST], &[]);
    assert_eq!(
        publication(&exposure, Scope::Internal).map(|publication| publication.hostnames.len()),
        Some(1)
    );
    assert!(publication(&exposure, Scope::External).is_none());
}

#[test]
fn an_exposure_ending_still_claims_its_names() {
    // Terminating with its finalizer, it is published until it is gone.
    let mut leaving = exposure("git", "git", Some("2026-01-01T00:00:00Z"), &[HOST], &[]);
    leaving.meta_mut().deletion_timestamp = Some(time("2026-01-02T00:00:00Z"));
    let coming = exposure("tools", "git", Some("2026-01-03T00:00:00Z"), &[HOST], &[]);
    assert_eq!(
        claimed(&[HOST], Scope::Internal, &coming, &[&leaving]),
        vec![HOST]
    );
}
