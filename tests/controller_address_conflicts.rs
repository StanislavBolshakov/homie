//! An Exposure that names an address against what is in its way: a record of
//! somebody else's, a hostname claimed by an older Exposure or by a foreign
//! route, a route of before that cannot go, and a spec the model refuses.
//! The stand-ins are those of `controller_address.rs`, where the behaviour
//! without a conflict is.

mod common;

use common::address::{
    NAME, OTHER, OTHER_V4, V4, V6, addressed, kept, listed, no_route, record, verdict, with_target,
};
use common::fake_api::Kind;
use common::pass::{self, condition, exposure, held, route};
use common::records::{Rig, VIP, internal, marker, shape};
use homie::api::SpecAddress;
use homie::api::conditions::reason;
use kube::Resource;
use kube::core::DynamicObject;
use kube::runtime::watcher::Event;
use serde_json::json;

#[tokio::test]
async fn a_record_of_somebody_else_is_a_conflict_whatever_its_family() {
    for (seeded, family) in [(OTHER_V4, "A"), ("2001:db8::99", "AAAA"), (V4, "A")] {
        let rig = Rig::start(true, true, None).await;
        rig.router.seed(NAME, seeded, "");

        pass::pass(&rig.ctx, &addressed(V4, &[NAME])).await;

        let (state, why, message) = rig.router_condition();
        assert_eq!(
            (state.as_str(), why.as_str()),
            ("False", reason::CONFLICTING_RECORD),
            "{family}"
        );
        assert!(
            message.contains(&format!(
                "has an {family} record {seeded} without a marker of homie"
            )),
            "{message}"
        );
        assert!(rig.status().published.is_empty());
        assert_eq!(
            rig.router.records(NAME),
            [(seeded.to_owned(), String::new())]
        );
        assert_eq!(rig.router.writes(), 0, "nothing is written next to it");
        assert_eq!(verdict(&rig.status(), "Ready").0, "False");
        assert_eq!(verdict(&rig.status(), "Degraded").0, "True");
        assert_eq!(rig.events()[0].1, reason::CONFLICTING_RECORD);
    }
}

#[tokio::test]
async fn a_marker_of_another_exposure_is_a_conflict() {
    let rig = Rig::start(true, false, None).await;
    rig.router
        .seed(NAME, V4, "homie/owner=home-1/git/other/uid-9");

    pass::pass(&rig.ctx, &addressed(V4, &[NAME])).await;

    let (_, why, message) = rig.router_condition();
    assert_eq!(why, reason::CONFLICTING_RECORD);
    assert!(
        message.contains("marked for another owner: homie/owner=home-1/git/other/uid-9"),
        "{message}"
    );
    assert_eq!(
        rig.router.records(NAME),
        [(
            V4.to_owned(),
            "homie/owner=home-1/git/other/uid-9".to_owned()
        )]
    );
}

#[tokio::test]
async fn a_hostname_an_older_exposure_claims_is_not_written() {
    let mut rig = Rig::start(true, false, None).await;
    // This Exposure is from January; one without a time is older.
    let mut younger = addressed(V4, &[OTHER, NAME]);
    younger.meta_mut().creation_timestamp =
        Some(serde_json::from_value(json!("2026-01-02T00:00:00Z")).expect("a time"));
    pass::pass(&rig.ctx, &kept(&rig, &younger)).await;
    assert_eq!(rig.router.records(NAME).len(), 1);
    assert_eq!(rig.router.records(OTHER).len(), 1);

    // The older one turns up, with the same name. It is an Exposure of a
    // Service: what claims a name is the publication, not the target.
    let mut older = exposure(&[NAME], &[]);
    older.meta_mut().namespace = Some("old".to_owned());
    older.meta_mut().uid = Some("uid-9".to_owned());
    rig.known.apply_watcher_event(&Event::Apply(older));
    pass::pass(&rig.ctx, &held(&rig.api)).await;

    let status = rig.status();
    let route = condition(&status, "InternalRouteReady");
    assert_eq!(
        (route.status.as_str(), route.reason.as_str()),
        ("False", reason::HOSTNAME_CONFLICT)
    );
    assert!(
        route.message.ends_with(
            "host-01.example.com are claimed elsewhere; the other hostnames are published"
        ),
        "{}",
        route.message
    );
    assert!(
        rig.router.records(NAME).is_empty(),
        "the name is not ours any more"
    );
    assert_eq!(
        rig.router.records(OTHER),
        [record(V4)],
        "the other name is published"
    );
    assert_eq!(status.published, [internal(OTHER)]);
    assert_eq!(verdict(&status, "Ready").0, "False");
}

#[tokio::test]
async fn a_hostname_a_foreign_route_claims_is_not_written() {
    let mut rig = Rig::start(true, false, None).await;
    let foreign: DynamicObject = serde_json::from_value(json!({
        "apiVersion": "traefik.io/v1alpha1",
        "kind": "IngressRoute",
        "metadata": { "name": "foreign", "namespace": "elsewhere" },
        "spec": {
            "entryPoints": ["private"],
            "routes": [{
                "kind": "Rule",
                "match": "Host(`host-01.example.com`)",
                "services": [{ "kind": "Service", "name": "theirs", "port": 80 }]
            }]
        }
    }))
    .expect("a route that is not ours");
    rig.routes.apply_watcher_event(&Event::Apply(foreign));

    pass::pass(&rig.ctx, &addressed(V4, &[NAME])).await;

    let status = rig.status();
    assert_eq!(
        no_route(&status),
        (
            "False".to_owned(),
            reason::HOSTNAME_CONFLICT.to_owned(),
            "every hostname is claimed elsewhere: host-01.example.com; nothing is published"
                .to_owned()
        )
    );
    assert!(rig.router.records(NAME).is_empty());
    assert!(status.published.is_empty());
    assert!(
        rig.api.writes(Kind::Route).is_empty(),
        "the foreign route is not touched"
    );
}

#[tokio::test]
async fn when_the_route_of_before_cannot_go_for_now_the_records_stay() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &kept(&rig, &exposure(&[NAME], &[]))).await;
    assert!(route(&rig.api).is_some());
    let next = rig.changed(|next| {
        next.spec.service_ref = None;
        next.spec.address = Some(SpecAddress::new(V4));
    });
    rig.api.refuse_routes(Some(500));

    let again = pass::pass(&rig.ctx, &next).await;

    assert!(again.retry, "the next pass may remove the route");
    assert_eq!(
        verdict(&rig.status(), "InternalRouteReady"),
        ("False".to_owned(), reason::FAILED.to_owned())
    );
    // The name still resolves to the VIP, and the route is still there.
    assert!(route(&rig.api).is_some());
    assert_eq!(rig.router.records(NAME), [(VIP.to_owned(), marker())]);
    assert_eq!(
        verdict(&rig.status(), "MikroTikReady"),
        ("False".to_owned(), reason::ROUTE_NOT_READY.to_owned())
    );

    // The API server is back: the route goes, and the records follow.
    rig.api.refuse_routes(None);
    pass::pass(&rig.ctx, &held(&rig.api)).await;

    assert!(route(&rig.api).is_none());
    assert_eq!(rig.router.records(NAME), [record(V4)]);
    assert_eq!(
        verdict(&rig.status(), "Ready"),
        ("True".to_owned(), reason::ALL_READY.to_owned())
    );
}

#[tokio::test]
async fn when_the_route_of_before_cannot_go_for_good_the_records_stay() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &kept(&rig, &exposure(&[NAME], &[]))).await;
    assert!(route(&rig.api).is_some());
    // A route of somebody else takes the name of ours, so ours cannot go:
    // the delete is refused for good, not for now.
    let theirs = json!({
        "apiVersion": "traefik.io/v1alpha1",
        "kind": "IngressRoute",
        "metadata": { "name": "git-internal", "namespace": "git", "labels": { "team": "home" } },
        "spec": { "routes": [{ "match": "Host(`theirs.example.com`)" }] },
    });
    rig.api.put(Kind::Route, "git", "git-internal", theirs);
    let next = rig.changed(|next| {
        next.spec.service_ref = None;
        next.spec.address = Some(SpecAddress::new(V4));
    });

    let again = pass::pass(&rig.ctx, &next).await;

    assert!(!again.retry, "the conflict is not mended by another pass");
    let status = rig.status();
    assert_eq!(
        verdict(&status, "InternalRouteReady"),
        ("False".to_owned(), reason::OBJECT_NAME_CONFLICT.to_owned())
    );
    // The records of an address do not depend on a route: while the route of
    // before cannot go, they stay, and the name keeps resolving.
    assert_eq!(rig.router.records(NAME), [(VIP.to_owned(), marker())]);
    assert_eq!(status.published, [internal(NAME)]);
    assert_eq!(
        verdict(&status, "MikroTikReady"),
        ("False".to_owned(), reason::ROUTE_NOT_READY.to_owned())
    );

    // The foreign route is taken away by hand: the records follow the address.
    rig.api.remove(Kind::Route, "git", "git-internal");
    pass::pass(&rig.ctx, &held(&rig.api)).await;

    assert!(route(&rig.api).is_none());
    assert_eq!(rig.router.records(NAME), [record(V4)]);
    let status = rig.status();
    assert_eq!(
        verdict(&status, "Ready"),
        ("True".to_owned(), reason::ALL_READY.to_owned())
    );
    assert_eq!(status.published, [internal(NAME)]);
}

#[tokio::test]
async fn a_spec_that_names_both_a_service_and_an_address_or_neither_is_refused() {
    for (address, said) in [
        (
            None,
            "the spec is not valid: none of spec.serviceRef, spec.address, spec.addresses and spec.routes is set: exactly one of them is",
        ),
        (
            Some(V4),
            "the spec is not valid: more than one of spec.serviceRef, spec.address, spec.addresses and spec.routes is set: exactly one of them is",
        ),
    ] {
        let rig = Rig::start(true, false, None).await;
        let mut exposure = exposure(&[NAME], &[]);
        exposure.spec.address = address.map(SpecAddress::new);
        if address.is_none() {
            exposure.spec.service_ref = None;
        }
        pass::pass(&rig.ctx, &kept(&rig, &exposure)).await;

        let status = rig.status();
        for kind in ["InternalRouteReady", "CoreDNSReady", "MikroTikReady"] {
            assert_eq!(
                shape(condition(&status, kind)),
                (
                    "False".to_owned(),
                    reason::FAILED.to_owned(),
                    said.to_owned()
                ),
                "{kind}"
            );
        }
        assert_eq!(
            verdict(&status, "Ready"),
            ("False".to_owned(), reason::FAILED.to_owned())
        );
        assert!(rig.router.records(NAME).is_empty());
        assert_eq!(rig.router.writes(), 0);
        assert!(rig.api.writes(Kind::Route).is_empty());
    }
}

#[tokio::test]
async fn an_address_with_the_external_publication_is_refused() {
    let rig = Rig::start(true, false, None).await;

    pass::pass(
        &rig.ctx,
        &kept(&rig, &with_target(Some(V4), &[NAME], &["www.example.com"])),
    )
    .await;

    let said = "the spec is not valid: an Exposure with spec.address or spec.addresses publishes inside only: the external publication is not allowed with it";
    let status = rig.status();
    for kind in [
        "InternalRouteReady",
        "ExternalRouteReady",
        "CoreDNSReady",
        "MikroTikReady",
        "ExternalDNSReady",
    ] {
        assert_eq!(
            common::records::shape(condition(&status, kind)),
            (
                "False".to_owned(),
                reason::FAILED.to_owned(),
                said.to_owned()
            ),
            "{kind}"
        );
    }
    assert!(rig.router.records(NAME).is_empty());
    assert_eq!(rig.router.writes(), 0);
}

#[tokio::test]
async fn an_address_that_is_not_one_is_refused() {
    let rig = Rig::start(true, false, None).await;

    pass::pass(&rig.ctx, &kept(&rig, &addressed("192.0.2.10/24", &[NAME]))).await;

    let status = rig.status();
    assert_eq!(
        shape(condition(&status, "MikroTikReady")),
        (
            "False".to_owned(),
            reason::FAILED.to_owned(),
            "the spec is not valid: spec.address \"192.0.2.10/24\" is not an IPv4 or an IPv6 address".to_owned()
        )
    );
    assert!(rig.router.records(NAME).is_empty());
    assert_eq!(rig.router.writes(), 0);
}

#[tokio::test]
async fn an_address_of_the_list_that_is_not_one_is_refused() {
    // The API server refuses it by its rule; the model refuses it again.
    let rig = Rig::start(true, false, None).await;

    pass::pass(
        &rig.ctx,
        &kept(&rig, &listed(&[V4, "192.0.2.10/24", V6], &[NAME])),
    )
    .await;

    assert_eq!(
        shape(condition(&rig.status(), "MikroTikReady")),
        (
            "False".to_owned(),
            reason::FAILED.to_owned(),
            "the spec is not valid: spec.addresses[1] \"192.0.2.10/24\" is not an IPv4 or an IPv6 address".to_owned()
        )
    );
    assert!(rig.router.records(NAME).is_empty());
    assert_eq!(rig.router.writes(), 0);
}

#[tokio::test]
async fn a_spec_the_model_refuses_keeps_the_names_of_the_pass_before() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &kept(&rig, &addressed(V4, &[NAME]))).await;
    assert_eq!(rig.router.records(NAME), [record(V4)]);
    let writes = rig.router.writes();
    let next = rig.changed(|next| {
        next.spec.address = Some(SpecAddress::new("192.0.2.10/24"));
    });

    pass::pass(&rig.ctx, &next).await;

    let status = rig.status();
    assert_eq!(
        status.published,
        [internal(NAME)],
        "the names of the pass before stay in the status"
    );
    assert_eq!(
        rig.router.records(NAME),
        [record(V4)],
        "nothing outside is touched"
    );
    assert_eq!(rig.router.writes(), writes, "the router is not written to");
    assert_eq!(
        verdict(&status, "Ready"),
        ("False".to_owned(), reason::FAILED.to_owned())
    );
}

#[tokio::test]
async fn a_refused_spec_says_the_error_also_where_the_provider_is_off() {
    // No DNS provider is configured. The part is asked for by the spec, and
    // what is wrong is the spec: the conditions say `Failed` with it, and
    // not the state of a provider that is off.
    let rig = Rig::start(false, false, None).await;

    pass::pass(&rig.ctx, &kept(&rig, &addressed("192.0.2.10/24", &[NAME]))).await;

    let status = rig.status();
    assert_eq!(
        verdict(&status, "MikroTikReady"),
        ("False".to_owned(), reason::FAILED.to_owned())
    );
    assert!(
        condition(&status, "MikroTikReady")
            .message
            .starts_with("the spec is not valid"),
        "{}",
        condition(&status, "MikroTikReady").message
    );
}

#[tokio::test]
async fn a_hostname_a_foreign_route_claims_later_loses_its_record() {
    let mut rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &kept(&rig, &addressed(V4, &[NAME]))).await;
    assert_eq!(rig.router.records(NAME).len(), 1);

    // A route that is not ours starts answering for the name.
    let foreign: DynamicObject = serde_json::from_value(json!({
        "apiVersion": "traefik.io/v1alpha1",
        "kind": "IngressRoute",
        "metadata": { "name": "foreign", "namespace": "elsewhere" },
        "spec": {
            "entryPoints": ["private"],
            "routes": [{
                "kind": "Rule",
                "match": "Host(`host-01.example.com`)",
                "services": [{ "kind": "Service", "name": "theirs", "port": 80 }]
            }]
        }
    }))
    .expect("a route that is not ours");
    rig.routes.apply_watcher_event(&Event::Apply(foreign));

    pass::pass(&rig.ctx, &held(&rig.api)).await;

    // A hostname claimed by someone else loses its records, for an address
    // as for a Service: only a route that cannot go leaves them in place.
    assert!(
        rig.router.records(NAME).is_empty(),
        "{:?}",
        rig.router.records(NAME)
    );
    let status = rig.status();
    assert!(status.published.is_empty());
    assert_eq!(
        shape(condition(&status, "InternalRouteReady")),
        (
            "False".to_owned(),
            reason::HOSTNAME_CONFLICT.to_owned(),
            "every hostname is claimed elsewhere: host-01.example.com; nothing is published"
                .to_owned()
        )
    );
}
