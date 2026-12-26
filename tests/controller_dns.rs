//! The DNS step of the controller, end to end: the pass against the API
//! server that is not one, and a real provider, that of MikroTik, against the
//! stand-in for its router. The order of the requests is the order of the
//! pass: the route, then the records, then the status, then the events.
//!
//! The step is one for both DNS providers; CoreDNS is exercised against its
//! real server in `coredns_update.rs`. What the step says of a provider that
//! is off is in `controller_records.rs`.

mod common;

use std::sync::Arc;

use common::pass::{self, HOST, condition, exposure, held, stored};
use common::records::{Rig, VIP, internal, marker, shape};
use homie::api::conditions::reason;
use homie::api::{ExposureStatus, SpecHostname};
use homie::controller::finalizer::FINALIZER;
use homie::controller::reconcile;
use kube::Resource;
use kube::runtime::watcher::Event;
use serde_json::json;

const SECOND: &str = "second.example.com";
const HELD: &str = "the internal route is not in place: the records are left as they are";

#[tokio::test]
async fn the_record_follows_the_internal_route_and_a_provider_that_is_off_does_not_count() {
    let rig = Rig::start(true, true, None).await;
    let exposure = exposure(&[HOST], &[]);

    pass::pass(&rig.ctx, &exposure).await;

    // The route, then the record with the VIP of the configuration.
    assert_eq!(rig.router.records(HOST), [(VIP.to_owned(), marker())]);
    let status = rig.status();
    assert_eq!(
        rig.router_condition(),
        (
            "True".to_owned(),
            reason::APPLIED.to_owned(),
            "1 hostname has its records".to_owned()
        )
    );
    // CoreDNS is off in the configuration: nothing is asked of it, and the
    // part counts for neither `Ready` nor `Degraded`.
    assert_eq!(
        shape(condition(&status, "CoreDNSReady")),
        (
            "False".to_owned(),
            reason::PROVIDER_OFF.to_owned(),
            "no CoreDNS provider is configured: nothing is asked of it".to_owned()
        )
    );
    let ready = condition(&status, "Ready");
    assert_eq!(
        (ready.status.as_str(), ready.reason.as_str()),
        ("True", reason::ALL_READY)
    );
    assert_eq!(condition(&status, "Degraded").status, "False");
    assert_eq!(status.published, [internal(HOST)]);

    // What turned is `Ready`: one event says so, and nothing else.
    let events = rig.events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].0, "Normal");
    assert_eq!(events[0].1, "Published");

    // Again, nothing changed.
    rig.api.clear_sent();
    pass::pass(&rig.ctx, &held(&rig.api)).await;
    assert!(rig.events().is_empty());
    assert!(rig.api.sent().iter().all(|sent| sent.method != "POST"));
}

#[tokio::test]
async fn a_hostname_an_older_exposure_claims_is_given_up_with_its_record() {
    let mut rig = Rig::start(true, false, None).await;
    // This Exposure is from January; one without a time is older.
    let mut younger = exposure(&[HOST], &[]);
    younger.meta_mut().creation_timestamp =
        Some(serde_json::from_value(json!("2026-01-02T00:00:00Z")).expect("a time"));
    stored(&rig.api, &younger);
    pass::pass(&rig.ctx, &younger).await;
    assert_eq!(rig.router.records(HOST).len(), 1);

    // The older one turns up, with the same name.
    let mut older = exposure(&[HOST], &[]);
    older.meta_mut().namespace = Some("old".to_owned());
    older.meta_mut().name = Some("git".to_owned());
    rig.known.apply_watcher_event(&Event::Apply(older));
    pass::pass(&rig.ctx, &younger).await;

    let status = rig.status();
    let route = condition(&status, "InternalRouteReady");
    assert_eq!(
        (route.status.as_str(), route.reason.as_str()),
        ("False", reason::HOSTNAME_CONFLICT)
    );
    assert!(
        rig.router.records(HOST).is_empty(),
        "the name is not ours any more"
    );
    assert!(rig.status().published.is_empty());
}

#[tokio::test]
async fn a_route_refused_for_good_takes_its_records_with_it() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;
    assert_eq!(rig.router.records(HOST), [(VIP.to_owned(), marker())]);
    // A route of somebody else's takes the name of ours: ours can never be
    // made again.
    let theirs = json!({
        "apiVersion": "traefik.io/v1alpha1",
        "kind": "IngressRoute",
        "metadata": { "name": "git-internal", "namespace": "git", "labels": { "team": "home" } },
        "spec": { "routes": [{ "match": "Host(`theirs.example.com`)" }] },
    });
    rig.api.put(
        common::fake_api::Kind::Route,
        "git",
        "git-internal",
        theirs.clone(),
    );
    let next = rig.changed(|next| {
        next.spec
            .internal
            .hostnames
            .push(SpecHostname::new("ci.example.com"));
    });

    let again = pass::pass(&rig.ctx, &next).await;

    assert!(!again.retry, "a conflict is not mended by another pass");
    assert!(
        rig.router.records(HOST).is_empty(),
        "a name homie does not route never resolves to the VIP"
    );
    let status = rig.status();
    let records = condition(&status, "MikroTikReady");
    assert_eq!(
        (records.status.as_str(), records.reason.as_str()),
        ("True", reason::APPLIED),
        "{}",
        records.message
    );
    assert!(
        status.published.is_empty(),
        "nothing published, nothing left"
    );
    let route = condition(&status, "InternalRouteReady");
    assert_eq!(
        (route.status.as_str(), route.reason.as_str()),
        ("False", reason::OBJECT_NAME_CONFLICT)
    );
    assert_eq!(
        pass::route(&rig.api),
        Some(theirs),
        "the foreign route is not touched"
    );
}

#[tokio::test]
async fn a_record_of_somebody_else_is_a_conflict_and_a_warning() {
    let rig = Rig::start(true, true, None).await;
    rig.router.seed(HOST, "192.0.2.11", "");

    pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;

    let (state, reason, message) = rig.router_condition();
    assert_eq!(
        (state.as_str(), reason.as_str()),
        ("False", reason::CONFLICTING_RECORD)
    );
    assert!(message.contains("without a marker of homie"), "{message}");
    assert!(rig.status().published.is_empty());
    assert_eq!(
        rig.router.records(HOST),
        [("192.0.2.11".to_owned(), String::new())]
    );
    let events = rig.events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].0, "Warning");
    assert_eq!(events[0].1, reason::CONFLICTING_RECORD);
}

#[tokio::test]
async fn when_the_route_fails_for_now_the_records_stay_and_nothing_is_sent() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;
    assert_eq!(rig.router.records(HOST).len(), 1);

    // The spec changes, and the API server refuses the new route.
    // As the watch hands it on: with the status of the pass before.
    let mut changed = held(&rig.api);
    changed
        .spec
        .internal
        .hostnames
        .push(SpecHostname::new(SECOND));
    changed.meta_mut().generation = Some(2);
    stored(&rig.api, &changed);
    rig.api.refuse_routes(Some(500));
    let before = rig.router.requests().len();

    let again = pass::pass(&rig.ctx, &changed).await;
    assert!(again.retry);
    assert_eq!(
        rig.router_condition(),
        (
            "False".to_owned(),
            reason::ROUTE_NOT_READY.to_owned(),
            HELD.to_owned()
        )
    );
    assert_eq!(
        rig.router.requests().len(),
        before,
        "nothing reached the router"
    );
    assert_eq!(
        rig.router.records(HOST).len(),
        1,
        "and the record is as it was"
    );
    assert_eq!(
        rig.status().published,
        [internal(HOST)],
        "and the status says so"
    );

    // The API server is back: the records follow.
    rig.api.refuse_routes(None);
    pass::pass(&rig.ctx, &changed).await;
    assert_eq!(rig.router_condition().0, "True");
    assert_eq!(rig.status().published, [internal(HOST), internal(SECOND)]);
}

#[tokio::test]
async fn a_name_that_leaves_the_spec_loses_its_record_and_its_place_in_the_status() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;
    let mut changed = held(&rig.api);
    changed
        .spec
        .internal
        .hostnames
        .push(SpecHostname::new(SECOND));
    changed.meta_mut().generation = Some(2);
    stored(&rig.api, &changed);
    pass::pass(&rig.ctx, &changed).await;
    assert_eq!(rig.status().published.len(), 2);

    let mut left = held(&rig.api);
    left.spec.internal.hostnames = vec![SpecHostname::new(SECOND)];
    left.meta_mut().generation = Some(3);
    stored(&rig.api, &left);
    pass::pass(&rig.ctx, &left).await;

    assert!(rig.router.records(HOST).is_empty());
    assert_eq!(rig.router.records(SECOND).len(), 1);
    assert_eq!(rig.status().published, [internal(SECOND)]);
}

#[tokio::test]
async fn a_publication_turned_off_removes_its_records() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;

    let mut off = held(&rig.api);
    off.spec.internal.enabled = false;
    off.spec.internal.hostnames.clear();
    off.meta_mut().generation = Some(2);
    stored(&rig.api, &off);
    pass::pass(&rig.ctx, &off).await;

    assert!(rig.router.records(HOST).is_empty());
    assert_eq!(rig.router_condition().1, reason::DISABLED);
    assert!(rig.status().published.is_empty());
}

#[tokio::test]
async fn a_deletion_removes_the_records_then_the_finalizer() {
    let rig = Rig::start(true, true, None).await;
    pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;
    let deleting = rig.deleting();
    rig.api.clear_sent();

    let again = pass::pass(&rig.ctx, &deleting).await;
    assert_eq!(again.after, None);
    assert!(rig.router.records(HOST).is_empty());
    let wire = pass::requests(&rig.api.sent());
    let removed = wire
        .iter()
        .position(|line| line.contains("ingressroutes/git-internal") && line.starts_with("DELETE"))
        .expect("the route is removed");
    let finalized = wire
        .iter()
        .position(|line| line.ends_with("exposures/git"))
        .expect("the finalizer is removed");
    assert!(
        removed < finalized,
        "the route, then the records, then the finalizer"
    );
    assert!(
        !held(&rig.api)
            .meta()
            .finalizers
            .clone()
            .unwrap_or_default()
            .contains(&FINALIZER.to_owned())
    );
    // CoreDNS is off in this rig: it is not asked, and nothing warns.
    let events = rig.events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].1, "Unpublished");
}

#[tokio::test]
async fn a_deletion_without_a_provider_is_completed_and_nothing_warns() {
    // A pass before wrote the record; then the section of the provider was
    // dropped from the configuration. The provider was turned off on purpose:
    // the deletion is not blocked, and no warning is written.
    let rig = Rig::start(false, true, None).await;
    let mut exposure = held(&rig.api);
    exposure.status = Some(ExposureStatus {
        published: vec![internal(HOST)],
        ..ExposureStatus::default()
    });
    stored(&rig.api, &exposure);
    let deleting = rig.deleting();

    let again = pass::pass(&rig.ctx, &deleting).await;
    assert_eq!(again.after, None, "the deletion is not blocked");
    assert!(
        held(&rig.api)
            .meta()
            .finalizers
            .clone()
            .unwrap_or_default()
            .is_empty()
    );
    let events = rig.events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].1, "Unpublished");
}

#[tokio::test]
async fn a_deletion_whose_route_cannot_go_touches_no_record() {
    let rig = Rig::start(true, true, None).await;
    pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;
    rig.api.refuse_routes(Some(500));
    let deleting = rig.deleting();

    let again = pass::pass(&rig.ctx, &deleting).await;
    assert!(again.retry, "the route may go on the next pass");
    assert_eq!(
        held(&rig.api).meta().finalizers,
        Some(vec![FINALIZER.to_owned()]),
        "the object stays"
    );
    assert_eq!(
        rig.router.records(HOST).len(),
        1,
        "the records wait for the route: it goes first"
    );
    assert!(
        rig.events()
            .iter()
            .all(|(_, reason, _)| reason != "Unpublished"),
        "the cleanup is not over: {:?}",
        rig.events()
    );

    // The route goes: the records follow, and the object with them.
    rig.api.refuse_routes(None);
    let again = pass::pass(&rig.ctx, &held(&rig.api)).await;
    assert_eq!(again.after, None);
    assert!(rig.router.records(HOST).is_empty());
    let events = rig.events();
    let last = events.last().expect("the cleanup is announced");
    assert_eq!(
        (last.0.as_str(), last.1.as_str()),
        ("Normal", "Unpublished")
    );
}

#[tokio::test]
async fn the_object_gone_while_the_pass_ran_is_no_failure_and_says_nothing() {
    let rig = Rig::start(true, true, None).await;
    pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;
    let deleting = rig.deleting();
    // The read of the route is held back: while the pass waits there, the
    // object goes away, as it does when a pass before already removed the
    // finalizer and the API server let the object go.
    let gate = rig
        .api
        .hold(|sent| sent.method == "GET" && sent.path.ends_with("/ingressroutes/git-internal"))
        .await;
    let outcome = {
        let ctx = std::sync::Arc::clone(&rig.ctx);
        tokio::spawn(async move {
            homie::controller::reconcile::reconcile(std::sync::Arc::new(deleting), ctx).await
        })
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !rig
        .api
        .sent()
        .iter()
        .any(|sent| sent.method == "GET" && sent.path.ends_with("/ingressroutes/git-internal"))
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the pass never reached the route"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    rig.api
        .remove(common::fake_api::Kind::Exposure, "git", "git");
    drop(gate);

    outcome
        .await
        .expect("the pass ends")
        .expect("a 404 on the object itself is the end of the pass, not a failure");
    assert!(
        rig.router.records(HOST).is_empty(),
        "what the pass removed before the object went, stays removed"
    );
    assert!(
        rig.events()
            .iter()
            .all(|(_, reason, _)| reason != "Unpublished"),
        "the cleanup did not finish: {:?}",
        rig.events()
    );
    assert_eq!(
        rig.ctx.failures("git/git"),
        0,
        "the pass did not count as a failure"
    );
}

#[tokio::test]
async fn a_deletion_whose_record_cannot_be_removed_keeps_the_finalizer() {
    let rig = Rig::start(true, false, None).await;
    pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;
    // The user of homie is not accepted any more.
    rig.router.change_password();
    let deleting = rig.deleting();

    let again = pass::pass(&rig.ctx, &deleting).await;
    assert!(again.retry);
    assert_eq!(
        held(&rig.api).meta().finalizers,
        Some(vec![FINALIZER.to_owned()]),
        "the object stays"
    );
    assert_eq!(
        rig.router.records(HOST).len(),
        1,
        "the record is there until it can go"
    );
}

#[tokio::test]
async fn a_failure_that_keeps_failing_is_said_once() {
    let rig = Rig::start(true, true, None).await;
    let exposure = exposure(&[HOST], &[]);
    for number in 1..=30 {
        rig.router.fail(
            number,
            "500 Internal Server Error",
            r#"{"detail":"no memory","error":500,"message":"Internal Server Error"}"#,
        );
    }
    let ctx = Arc::clone(&rig.ctx);
    for _ in 0..4 {
        reconcile::reconcile(Arc::new(exposure.clone()), Arc::clone(&ctx))
            .await
            .expect("the pass is not an error of the API server");
    }
    let events = rig.events();
    assert_eq!(events.len(), 1, "once per streak: {events:?}");
    assert_eq!(events[0].0, "Warning");
    assert_eq!(events[0].1, "ProviderFailed");
    assert!(events[0].2.contains("3 passes in a row"), "{}", events[0].2);
}
