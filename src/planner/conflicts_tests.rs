use kube::Resource;
use serde_json::json;

use crate::api::{
    Exposure, ExposureSpec, Protocol, Publication, ServiceRef, SpecHostname, SpecRoute,
};
use crate::model::{Hostname, Scope};
use crate::planner::conflicts::{
    PortOwner, claimed_by_neighbours, claimed_tcp_port, publication, publishes_tcp_port, seniority,
};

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
            routes: None,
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

/// The Exposure with a TCP route on each port given, in place of its one
/// Service. The routes are named after their port.
fn tcp(exposure: &mut Exposure, ports: &[i32]) {
    exposure.spec.service_ref = None;
    exposure.spec.routes = Some(
        ports
            .iter()
            .map(|port| SpecRoute {
                name: format!("tcp-{port}"),
                protocol: Protocol::Tcp,
                port: *port,
                service_ref: ServiceRef {
                    name: "forgejo-ssh".to_owned(),
                    port: 22,
                },
            })
            .collect(),
    );
}

#[test]
fn the_older_exposure_keeps_the_tcp_port() {
    let mut older = exposure("git", "other", None, &[HOST], &[]);
    tcp(&mut older, &[22]);
    let mut younger = exposure("git", "git", Some("2026-02-01T00:00:00Z"), &[HOST], &[]);
    tcp(&mut younger, &[22, 2222]);
    let known = [&older, &younger];

    assert_eq!(
        claimed_tcp_port(22, &seniority(&younger), &known),
        Some(PortOwner {
            namespace: "git".to_owned(),
            name: "other".to_owned(),
            route: "tcp-22".to_owned(),
        })
    );
    assert_eq!(
        claimed_tcp_port(2222, &seniority(&younger), &known),
        None,
        "nobody older is on 2222"
    );
    // The older one is told about nobody: the port is its own.
    assert_eq!(claimed_tcp_port(22, &seniority(&older), &known), None);
    // Of several older ones, the oldest is named: one without a time is
    // older than one of January 2025.
    let mut dated = exposure("git", "first", Some("2025-01-01T00:00:00Z"), &[HOST], &[]);
    tcp(&mut dated, &[22]);
    let oldest = claimed_tcp_port(22, &seniority(&younger), &[&dated, &older, &younger])
        .map(|owner| owner.name);
    assert_eq!(oldest, Some("other".to_owned()));
    let mut dated_younger = exposure("git", "second", Some("2026-01-01T00:00:00Z"), &[HOST], &[]);
    tcp(&mut dated_younger, &[22]);
    let oldest = claimed_tcp_port(
        22,
        &seniority(&younger),
        &[&dated, &dated_younger, &younger],
    )
    .map(|owner| owner.name);
    assert_eq!(oldest, Some("first".to_owned()));
}

#[test]
fn a_tcp_port_counts_inside_only() {
    let mut inside = exposure("git", "other", None, &[HOST], &[]);
    tcp(&mut inside, &[22]);
    assert!(publishes_tcp_port(&inside, 22));
    assert!(!publishes_tcp_port(&inside, 23));
    // The publication turned off: the port is nobody's.
    let mut off = inside.clone();
    off.spec.internal.enabled = false;
    assert!(!publishes_tcp_port(&off, 22));
    // Published outside only: no route is made for it, so no port is taken.
    let mut outside = exposure("git", "other", None, &[], &[HOST]);
    tcp(&mut outside, &[22]);
    assert!(!publishes_tcp_port(&outside, 22));
    // An Exposure of the shorthand has no TCP route.
    assert!(!publishes_tcp_port(
        &exposure("git", "git", None, &[HOST], &[]),
        22
    ));
}
