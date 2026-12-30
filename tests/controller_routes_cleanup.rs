//! An Exposure with several routes and its records: the names resolve once
//! however many routes there are, they stay while one route does, a route
//! that leaves the spec and whose object cannot go is said by the condition,
//! and the deletion takes every object before the records and the finalizer.
//! And what a second controller finds.

mod common;

use common::fake_api::{FakeApi, Kind};
use common::pass::{
    self, Caches, HOST, condition, config_with_tcp, context_on, exposure_with_routes, held,
    requests, route_object, service, ssh_service, status, web,
};
use common::records::{Rig, internal};
use homie::api::conditions::reason;
use homie::controller::finalizer::FINALIZER;
use homie::renderer::LABEL_MANAGED_BY;
use kube::Resource;
use kube::runtime::watcher::Event;
use serde_json::json;

const WEB: &str = "/apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-web-internal";
const SERVICE: &str = "/api/v1/namespaces/git/services/forgejo";
const SSH_SERVICE: &str = "/api/v1/namespaces/git/services/forgejo-ssh";
const SSH: &str = "/apis/traefik.io/v1alpha1/namespaces/git/ingressroutetcps/git-ssh-internal";

/// Hands the caches of the rig what the server holds of the Exposure, as the
/// watches would after a pass.
fn watched(rig: &mut Rig) {
    for object in ["git-web-internal", "git-internal"] {
        if let Some(object) = rig.api.get(Kind::Route, "git", object) {
            let route = serde_json::from_value(object).expect("a route");
            rig.routes.apply_watcher_event(&Event::Apply(route));
        }
    }
    if let Some(object) = rig.api.get(Kind::TcpRoute, "git", "git-ssh-internal") {
        let route = serde_json::from_value(object).expect("a route");
        rig.tcp_routes.apply_watcher_event(&Event::Apply(route));
    }
}

#[tokio::test]
async fn the_names_resolve_once_however_many_routes_and_stay_while_one_does() {
    let mut rig = Rig::start_routes(true, true, None).await;
    pass::pass(&rig.ctx, &exposure_with_routes(&[HOST], &[])).await;
    // One record for the name: the routes share the publication.
    assert_eq!(rig.router.records(HOST).len(), 1);
    let status = rig.status();
    assert_eq!(status.published, [internal(HOST)]);
    assert_eq!(condition(&status, "Ready").status, "True");
    let events = rig.events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].1, "Published");

    // A route goes: the name still resolves, to the route that stays.
    watched(&mut rig);
    let next = rig.changed(|next| next.spec.routes = Some(vec![web()]));
    pass::pass(&rig.ctx, &next).await;
    assert_eq!(rig.router.records(HOST).len(), 1);
    assert!(route_object(&rig.api, Kind::TcpRoute, "ssh", "internal").is_none());
    assert_eq!(rig.status().routes.len(), 1);
    assert_eq!(condition(&rig.status(), "Ready").status, "True");
}

#[tokio::test]
async fn a_route_taken_out_of_the_spec_whose_object_cannot_go_says_so() {
    let mut rig = Rig::start_routes(true, true, None).await;
    pass::pass(&rig.ctx, &exposure_with_routes(&[HOST], &[])).await;
    watched(&mut rig);
    let next = rig.changed(|next| next.spec.routes = Some(vec![web()]));
    rig.api.refuse_routes(Some(500));
    rig.api.clear_sent();

    let again = pass::pass(&rig.ctx, &next).await;

    // The object that no spec names any more stays, and still takes the
    // connections of its port: the condition of the route says it.
    assert!(again.retry, "the next pass may mend it");
    assert!(route_object(&rig.api, Kind::TcpRoute, "ssh", "internal").is_some());
    let status = rig.status();
    assert_eq!(status.routes.len(), 1, "{:?}", status.routes);
    let internal = condition(&status, "InternalRouteReady");
    assert_eq!(
        (internal.status.as_str(), internal.reason.as_str()),
        ("False", reason::FAILED)
    );
    assert!(
        internal
            .message
            .starts_with("the route git-ssh-internal could not be removed"),
        "{}",
        internal.message
    );
    assert_eq!(condition(&status, "Ready").status, "False");

    // The server accepts again: the object goes, and the Exposure is ready.
    rig.api.refuse_routes(None);
    pass::pass(&rig.ctx, &next).await;
    assert!(route_object(&rig.api, Kind::TcpRoute, "ssh", "internal").is_none());
    assert_eq!(condition(&rig.status(), "Ready").status, "True");
}

#[tokio::test]
async fn when_no_route_is_in_place_the_names_do_not_resolve() {
    let mut rig = Rig::start_routes(true, true, None).await;
    pass::pass(&rig.ctx, &exposure_with_routes(&[HOST], &[])).await;
    assert_eq!(rig.router.records(HOST).len(), 1);
    watched(&mut rig);
    // The Services of both routes are gone: nothing answers on the address,
    // and nothing resolves to it.
    let next = rig.changed(|next| {
        for route in next.spec.routes.iter_mut().flatten() {
            route.service_ref.name = "gone".to_owned();
        }
    });
    pass::pass(&rig.ctx, &next).await;
    assert!(rig.router.records(HOST).is_empty());
    let status = rig.status();
    assert!(status.published.is_empty());
    for line in &status.routes {
        assert_eq!(
            (line.ready, line.reason.as_str()),
            (false, reason::SERVICE_NOT_FOUND)
        );
    }
}

#[tokio::test]
async fn a_deletion_removes_every_object_then_the_records_and_the_finalizer() {
    let rig = Rig::start_routes(true, true, None).await;
    pass::pass(&rig.ctx, &exposure_with_routes(&[HOST], &[])).await;
    assert_eq!(rig.router.records(HOST).len(), 1);
    let deleting = rig.deleting();
    rig.api.clear_sent();

    let again = pass::pass(&rig.ctx, &deleting).await;
    assert_eq!(again.after, None);
    assert!(route_object(&rig.api, Kind::Route, "web", "internal").is_none());
    assert!(route_object(&rig.api, Kind::TcpRoute, "ssh", "internal").is_none());
    assert!(rig.router.records(HOST).is_empty());
    assert!(
        !held(&rig.api)
            .meta()
            .finalizers
            .clone()
            .unwrap_or_default()
            .contains(&FINALIZER.to_owned())
    );
    let wire = requests(&rig.api.sent());
    let web = wire
        .iter()
        .position(|line| line.starts_with("DELETE") && line.ends_with("git-web-internal"))
        .expect("the HTTPS route goes");
    let ssh = wire
        .iter()
        .position(|line| line.starts_with("DELETE") && line.ends_with("git-ssh-internal"))
        .expect("the TCP route goes");
    let finalized = wire
        .iter()
        .position(|line| line.ends_with("exposures/git"))
        .expect("the finalizer goes");
    assert!(web < finalized && ssh < finalized, "{wire:?}");
    let events = rig.events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].1, "Unpublished");
}

#[tokio::test]
async fn a_deletion_whose_route_cannot_go_keeps_the_records_and_the_finalizer() {
    let rig = Rig::start_routes(true, true, None).await;
    pass::pass(&rig.ctx, &exposure_with_routes(&[HOST], &[])).await;
    let deleting = rig.deleting();
    rig.api.refuse_routes(Some(500));
    rig.api.clear_sent();

    let again = pass::pass(&rig.ctx, &deleting).await;
    assert!(again.retry, "the next pass may mend it");
    assert!(
        again
            .after
            .is_some_and(|after| after <= std::time::Duration::from_secs(5))
    );
    assert!(route_object(&rig.api, Kind::Route, "web", "internal").is_some());
    assert_eq!(
        rig.router.records(HOST).len(),
        1,
        "a name stops routing before it stops resolving"
    );
    let status = rig.status();
    let route = condition(&status, "InternalRouteReady");
    assert_eq!(
        (route.status.as_str(), route.reason.as_str()),
        ("False", reason::FAILED)
    );
    assert!(
        route.message.starts_with("the route could not be removed"),
        "{}",
        route.message
    );

    // The server accepts again: everything goes.
    rig.api.refuse_routes(None);
    pass::pass(&rig.ctx, &deleting).await;
    assert!(route_object(&rig.api, Kind::Route, "web", "internal").is_none());
    assert!(rig.router.records(HOST).is_empty());
    assert!(
        !held(&rig.api)
            .meta()
            .finalizers
            .clone()
            .unwrap_or_default()
            .contains(&FINALIZER.to_owned())
    );
}

#[tokio::test]
async fn a_second_controller_finds_every_object_in_place() {
    // After a restart the caches list what the server holds, and nothing
    // remembered of the pass before is needed.
    let api = FakeApi::start().await;
    let mut caches = Caches::served(&api, &[service(), ssh_service()]);
    let first = context_on(config_with_tcp(None), &api, &caches, false).await;
    let exposure = exposure_with_routes(&[HOST], &[]);
    pass::stored(&api, &exposure);
    pass::pass(&first, &exposure).await;
    assert!(
        api.sent()
            .iter()
            .any(|sent| sent.method == "PATCH" && sent.path.ends_with("git-ssh-internal"))
    );

    // What the watches list after a restart.
    for object in ["git-web-internal", "git-internal"] {
        if let Some(object) = api.get(Kind::Route, "git", object) {
            caches.route(object);
        }
    }
    if let Some(object) = api.get(Kind::TcpRoute, "git", "git-ssh-internal") {
        caches.tcp_route(object);
    }
    let second = context_on(config_with_tcp(None), &api, &caches, false).await;
    api.clear_sent();
    pass::pass(&second, &held(&api)).await;
    assert_eq!(
        requests(&api.sent()),
        [
            format!("GET {SERVICE}"),
            format!("GET {WEB}"),
            format!("GET {SSH_SERVICE}"),
            format!("GET {SSH}"),
            "GET /apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-external".to_owned(),
        ]
    );
    assert_eq!(status(&api).routes.len(), 2);
}

#[tokio::test]
async fn a_route_changed_by_hand_is_put_back_and_only_that_one() {
    let api = FakeApi::start().await;
    let mut caches = Caches::served(&api, &[service(), ssh_service()]);
    let ctx = context_on(config_with_tcp(None), &api, &caches, false).await;
    let exposure = exposure_with_routes(&[HOST], &[]);
    pass::stored(&api, &exposure);
    pass::pass(&ctx, &exposure).await;
    // A hand points the TCP route at another port.
    let mut touched = route_object(&api, Kind::TcpRoute, "ssh", "internal").unwrap();
    touched["spec"]["routes"][0]["services"][0]["port"] = json!(2222);
    api.put(Kind::TcpRoute, "git", "git-ssh-internal", touched.clone());
    caches.tcp_route(touched);
    api.clear_sent();

    pass::pass(&ctx, &held(&api)).await;
    assert_eq!(
        requests(&api.sent()),
        [
            format!("GET {SERVICE}"),
            format!("GET {WEB}"),
            format!("GET {SSH_SERVICE}"),
            format!("GET {SSH}"),
            format!("PATCH {SSH}"),
            "GET /apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-external".to_owned(),
        ]
    );
    let ssh = route_object(&api, Kind::TcpRoute, "ssh", "internal").unwrap();
    assert_eq!(ssh["spec"]["routes"][0]["services"][0]["port"], json!(22));
    assert_eq!(ssh["metadata"]["labels"][LABEL_MANAGED_BY], "homie");
}
