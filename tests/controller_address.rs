//! An Exposure that names an address, end to end: the pass against the API
//! server that is not one, and the provider of MikroTik against the stand-in
//! for its router. No Service is looked for, no route is made and nothing is
//! checked: the names have records, and the records follow the address.
//!
//! The conflicts and the refused specs are in `controller_address_conflicts.rs`.
//! The step is one for both DNS providers. What CoreDNS puts on the wire for
//! an address of either family is in `coredns_address.rs`.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::address::{
    NAME, NO_ROUTE, OTHER, OTHER_V4, THIRD_V4, V4, V6, addressed, kept, list, listed, no_route,
    publication, record, verdict,
};
use common::fake_api::Kind;
use common::pass::{self, condition, exposure, held, route};
use common::records::{Rig, VIP, internal, marker, shape};
use common::{DnsAnswer, closed_port, dns_server_that, fixture};
use homie::api::conditions::reason;
use homie::api::{ServiceRef, SpecAddress};
use kube::Resource;

#[tokio::test]
async fn an_address_gives_records_without_a_service_a_route_or_a_check() {
    let rig = Rig::start(true, true, None).await;

    pass::pass(&rig.ctx, &kept(&rig, &addressed(V4, &[NAME, OTHER]))).await;

    assert_eq!(rig.router.records(NAME), [record(V4)]);
    assert_eq!(rig.router.records(OTHER), [record(V4)]);
    assert!(rig.api.writes(Kind::Route).is_empty());
    assert!(route(&rig.api).is_none());
    assert!(
        rig.api
            .sent()
            .iter()
            .all(|sent| !sent.path.contains("/services")),
        "{:?}",
        pass::requests(&rig.api.sent())
    );
    let status = rig.status();
    assert_eq!(
        no_route(&status),
        (
            "False".to_owned(),
            reason::NOT_APPLICABLE.to_owned(),
            NO_ROUTE.to_owned()
        )
    );
    assert_eq!(
        shape(condition(&status, "MikroTikReady")),
        (
            "True".to_owned(),
            reason::APPLIED.to_owned(),
            "2 hostnames have their records".to_owned()
        )
    );
    // The route is not this Exposure's to deliver: `Ready` sums up the records.
    assert_eq!(
        verdict(&status, "Ready"),
        ("True".to_owned(), reason::ALL_READY.to_owned())
    );
    assert_eq!(
        verdict(&status, "Degraded"),
        ("False".to_owned(), reason::NOT_DEGRADED.to_owned())
    );
    // The publication is on.
    assert_eq!(status.internal.as_deref(), Some("Enabled"));
    assert_eq!(status.external.as_deref(), Some("Disabled"));
    // `status.published` is sorted by hostname.
    assert_eq!(status.published, [internal(NAME), internal(OTHER)]);
    let events = rig.events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(
        (events[0].0.as_str(), events[0].1.as_str()),
        ("Normal", "Published")
    );

    let wrote = rig.router.writes();
    assert_eq!(wrote, 2, "one record per hostname");
    rig.api.clear_sent();
    let again = pass::pass(&rig.ctx, &held(&rig.api)).await;
    assert_eq!(
        again.after,
        Some(Duration::from_secs(600)),
        "the drift interval alone"
    );
    assert!(!again.retry);
    assert!(rig.events().is_empty(), "nothing turned");
    assert!(
        rig.api
            .sent()
            .iter()
            .all(|sent| matches!(sent.method.as_str(), "GET" | "DELETE")),
        "no status, no finalizer, no event: {:?}",
        pass::requests(&rig.api.sent())
    );
    assert_eq!(rig.router.writes(), wrote, "nothing was written again");
}

#[tokio::test]
async fn the_readiness_check_is_not_run_for_an_address() {
    let asks = Arc::new(Mutex::new(0));
    let seen = Arc::clone(&asks);
    let resolver = dns_server_that(move || {
        *seen.lock().unwrap() += 1;
        DnsAnswer::NotFound
    })
    .await;
    let readiness = format!(
        "readiness:\n  resolver: '{resolver}'\n  port: {}\n  caFiles: ['{}']\n  insecureTLS: false\n  timeouts: {{ dns: 2, tcp: 2, tls: 2, http: 2 }}\n",
        closed_port().await,
        fixture().ca.display(),
    );
    let rig = Rig::start(true, false, Some(&readiness)).await;

    let again = pass::pass(&rig.ctx, &kept(&rig, &addressed(V4, &[NAME]))).await;

    assert_eq!(*asks.lock().unwrap(), 0, "no name was resolved for a check");
    assert_eq!(
        no_route(&rig.status()),
        (
            "False".to_owned(),
            reason::NOT_APPLICABLE.to_owned(),
            NO_ROUTE.to_owned()
        )
    );
    // No check is scheduled: the controller comes back for the drift alone.
    assert_eq!(again.after, Some(Duration::from_secs(600)));
}

#[tokio::test]
async fn a_changed_address_replaces_the_record() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &kept(&rig, &addressed(V4, &[NAME]))).await;
    assert_eq!(rig.router.records(NAME), [record(V4)]);

    let next = rig.changed(|next| next.spec.address = Some(SpecAddress::new(OTHER_V4)));
    pass::pass(&rig.ctx, &next).await;

    assert_eq!(rig.router.records(NAME), [record(OTHER_V4)]);
    assert_eq!(
        rig.router.count(NAME),
        1,
        "the old record is replaced, not doubled"
    );
    assert_eq!(
        verdict(&rig.status(), "Ready"),
        ("True".to_owned(), reason::ALL_READY.to_owned())
    );
}

/// The kind of every record the router was asked to write: a `PUT` creates,
/// a `PATCH` gives a record its address.
async fn kinds(rig: &Rig) -> Vec<String> {
    rig.router
        .requests()
        .iter()
        .filter(|request| matches!(request.method.as_str(), "PUT" | "PATCH"))
        .map(|request| {
            serde_json::from_str::<serde_json::Value>(&request.body).expect("a body")["type"]
                .as_str()
                .unwrap_or("")
                .to_owned()
        })
        .collect()
}

#[tokio::test]
async fn an_ipv6_address_is_an_aaaa_record_and_the_family_can_change_back_and_forth() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &kept(&rig, &addressed(V6, &[NAME]))).await;
    assert_eq!(rig.router.records(NAME), [record(V6)]);
    assert_eq!(kinds(&rig).await, ["AAAA"], "created as an AAAA record");
    assert_eq!(
        verdict(&rig.status(), "Ready"),
        ("True".to_owned(), reason::ALL_READY.to_owned())
    );

    // To IPv4.
    let next = rig.changed(|next| next.spec.address = Some(SpecAddress::new(V4)));
    pass::pass(&rig.ctx, &next).await;
    assert_eq!(rig.router.records(NAME), [record(V4)]);
    assert_eq!(
        rig.router.count(NAME),
        1,
        "nothing of the other family is left"
    );
    assert_eq!(
        kinds(&rig).await,
        ["AAAA", "A"],
        "one write: the record changes kind"
    );

    // And back.
    let next = rig.changed(|next| next.spec.address = Some(SpecAddress::new(V6)));
    pass::pass(&rig.ctx, &next).await;
    assert_eq!(rig.router.records(NAME), [record(V6)]);
    assert_eq!(rig.router.count(NAME), 1);
    assert_eq!(kinds(&rig).await, ["AAAA", "A", "AAAA"]);
}

#[tokio::test]
async fn from_a_service_to_an_address_the_route_goes_and_the_records_follow() {
    let rig = Rig::start(true, true, None).await;
    pass::pass(&rig.ctx, &kept(&rig, &exposure(&[NAME], &[]))).await;
    assert!(route(&rig.api).is_some(), "the Service had its route");
    assert_eq!(rig.router.records(NAME), [(VIP.to_owned(), marker())]);
    assert_eq!(rig.events().len(), 1, "{:?}", rig.events());

    let next = rig.changed(|next| {
        next.spec.service_ref = None;
        next.spec.address = Some(SpecAddress::new(V4));
    });
    pass::pass(&rig.ctx, &next).await;

    assert!(route(&rig.api).is_none(), "the route of before is gone");
    assert_eq!(
        rig.router.records(NAME),
        [record(V4)],
        "the name leads to the address now"
    );
    let status = rig.status();
    assert_eq!(
        no_route(&status),
        (
            "False".to_owned(),
            reason::NOT_APPLICABLE.to_owned(),
            NO_ROUTE.to_owned()
        )
    );
    assert_eq!(
        verdict(&status, "Ready"),
        ("True".to_owned(), reason::ALL_READY.to_owned())
    );
    // `Ready` did not turn: no event beyond the one of the first pass.
    assert_eq!(rig.events().len(), 1, "{:?}", rig.events());
}

#[tokio::test]
async fn from_an_address_to_a_service_the_route_comes_and_the_records_follow() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &kept(&rig, &addressed(V4, &[NAME]))).await;
    assert!(route(&rig.api).is_none());

    let next = rig.changed(|next| {
        next.spec.address = None;
        next.spec.service_ref = Some(ServiceRef {
            name: "forgejo".to_owned(),
            port: 3000,
        });
    });
    pass::pass(&rig.ctx, &next).await;

    assert!(route(&rig.api).is_some(), "the Service has its route");
    assert_eq!(rig.router.records(NAME), [(VIP.to_owned(), marker())]);
    let status = rig.status();
    assert_eq!(
        verdict(&status, "InternalRouteReady"),
        ("True".to_owned(), reason::APPLIED.to_owned())
    );
    assert_eq!(
        verdict(&status, "Ready"),
        ("True".to_owned(), reason::ALL_READY.to_owned())
    );
}

#[tokio::test]
async fn a_hostname_that_leaves_the_spec_loses_its_record() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &kept(&rig, &addressed(V4, &[NAME, OTHER]))).await;
    assert_eq!(rig.router.records(OTHER).len(), 1);

    let next = rig.changed(|next| next.spec.internal = publication(&[NAME]));
    pass::pass(&rig.ctx, &next).await;

    assert!(rig.router.records(OTHER).is_empty());
    assert_eq!(rig.router.records(NAME), [record(V4)]);
    assert_eq!(rig.status().published, [internal(NAME)]);
}

#[tokio::test]
async fn a_deleted_exposure_leaves_nothing_and_its_finalizer_goes() {
    let rig = Rig::start(true, true, None).await;
    pass::pass(&rig.ctx, &kept(&rig, &addressed(V4, &[NAME]))).await;
    assert_eq!(rig.router.records(NAME).len(), 1);

    let deleting = rig.deleting();
    let again = pass::pass(&rig.ctx, &deleting).await;

    assert!(!again.retry);
    assert!(rig.router.records(NAME).is_empty());
    assert!(
        held(&rig.api)
            .meta()
            .finalizers
            .as_deref()
            .is_none_or(|finalizers| finalizers.is_empty()),
        "the finalizer is gone"
    );
    assert_eq!(rig.events().len(), 2, "{:?}", rig.events());
    assert_eq!(
        (rig.events()[1].0.as_str(), rig.events()[1].1.as_str()),
        ("Normal", "Unpublished")
    );
}

#[tokio::test]
async fn a_record_disabled_by_hand_is_enabled_again_on_the_next_pass() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &kept(&rig, &addressed(V4, &[NAME]))).await;
    rig.router.disable(NAME);
    assert_eq!(rig.router.disabled(NAME), 1);

    pass::pass(&rig.ctx, &held(&rig.api)).await;

    assert_eq!(rig.router.disabled(NAME), 0);
    assert_eq!(rig.router.records(NAME), [record(V4)]);
}

/// The records of a name, sorted: the router keeps them in the order in
/// which they were made, and the order says nothing here.
fn sorted(mut records: Vec<(String, String)>) -> Vec<(String, String)> {
    records.sort();
    records
}

#[tokio::test]
async fn several_addresses_give_a_record_each_and_the_list_changes_record_by_record() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(
        &rig.ctx,
        &kept(&rig, &listed(&[V4, OTHER_V4, THIRD_V4], &[NAME, OTHER])),
    )
    .await;

    let three = sorted([record(V4), record(OTHER_V4), record(THIRD_V4)].into());
    assert_eq!(sorted(rig.router.records(NAME)), three);
    assert_eq!(sorted(rig.router.records(OTHER)), three);
    assert_eq!(rig.router.count(NAME), 3);
    assert_eq!(
        verdict(&rig.status(), "Ready"),
        ("True".to_owned(), reason::ALL_READY.to_owned())
    );
    assert_eq!(
        shape(condition(&rig.status(), "MikroTikReady")),
        (
            "True".to_owned(),
            reason::APPLIED.to_owned(),
            "2 hostnames have their records".to_owned()
        )
    );

    // In sync: nothing is written.
    let writes = rig.router.writes();
    pass::pass(&rig.ctx, &held(&rig.api)).await;
    assert_eq!(rig.router.writes(), writes);

    // One address leaves the list: its record goes, and the others stay.
    let next = rig.changed(|next| next.spec.addresses = Some(list(&[OTHER_V4, THIRD_V4])));
    pass::pass(&rig.ctx, &next).await;
    assert_eq!(
        sorted(rig.router.records(NAME)),
        sorted([record(OTHER_V4), record(THIRD_V4)].into())
    );
    assert_eq!(rig.router.writes(), writes + 2, "one deletion a hostname");

    // One joins.
    let next = rig.changed(|next| next.spec.addresses = Some(list(&[V4, THIRD_V4])));
    pass::pass(&rig.ctx, &next).await;
    assert_eq!(
        sorted(rig.router.records(NAME)),
        sorted([record(V4), record(THIRD_V4)].into())
    );
    assert_eq!(
        verdict(&rig.status(), "Ready"),
        ("True".to_owned(), reason::ALL_READY.to_owned())
    );
}

#[tokio::test]
async fn an_exposure_goes_from_one_address_to_several_and_back() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &kept(&rig, &addressed(V4, &[NAME]))).await;
    assert_eq!(rig.router.records(NAME), [record(V4)]);

    // To a list that begins with the address it had: that record stays, and
    // one is made next to it.
    let next = rig.changed(|next| {
        next.spec.address = None;
        next.spec.addresses = Some(list(&[V4, OTHER_V4]));
    });
    pass::pass(&rig.ctx, &next).await;
    assert_eq!(
        sorted(rig.router.records(NAME)),
        sorted([record(V4), record(OTHER_V4)].into())
    );
    assert_eq!(rig.router.count(NAME), 2);
    assert_eq!(
        verdict(&rig.status(), "Ready"),
        ("True".to_owned(), reason::ALL_READY.to_owned())
    );

    // Back to one address: the other record goes.
    let next = rig.changed(|next| {
        next.spec.addresses = None;
        next.spec.address = Some(SpecAddress::new(V4));
    });
    pass::pass(&rig.ctx, &next).await;
    assert_eq!(rig.router.records(NAME), [record(V4)]);
    assert_eq!(rig.router.count(NAME), 1);
}

#[tokio::test]
async fn addresses_of_both_families_give_an_a_and_an_aaaa_record() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &kept(&rig, &listed(&[V4, V6], &[NAME]))).await;
    assert_eq!(
        sorted(rig.router.records(NAME)),
        sorted([record(V4), record(V6)].into())
    );
    assert_eq!(kinds(&rig).await, ["A", "AAAA"]);
    assert_eq!(
        verdict(&rig.status(), "Ready"),
        ("True".to_owned(), reason::ALL_READY.to_owned())
    );

    // The IPv6 address leaves the list: its record goes, on the router as
    // on any provider, for the comment of a record says whose it is.
    let next = rig.changed(|next| next.spec.addresses = Some(list(&[V4])));
    pass::pass(&rig.ctx, &next).await;
    assert_eq!(rig.router.records(NAME), [record(V4)]);
    assert_eq!(rig.router.count(NAME), 1);
    assert_eq!(
        verdict(&rig.status(), "MikroTikReady"),
        ("True".to_owned(), reason::APPLIED.to_owned())
    );
}
