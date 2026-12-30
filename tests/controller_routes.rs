//! An Exposure with several routes, against an API server that is not one:
//! one object per route, a line per route in the status, and the fate of one
//! route apart from the others.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::fake_api::{FakeApi, Kind};
use common::pass::{
    Caches, HOST, condition, config, config_with_tcp, context_on, exposure, exposure_with_routes,
    held, pass, requests, route, route_object, route_status, service, ssh, ssh_service, status,
    stored, web,
};
use homie::api::conditions::reason;
use homie::api::{Exposure, Protocol, ServiceRef};
use homie::controller::Context;
use homie::renderer::{ANNOTATION_OWNER, LABEL_MANAGED_BY, LABEL_SCOPE, MANAGED_BY};
use kube::Resource;
use serde_json::json;

const WEB: &str = "/apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-web-internal";
const SSH: &str = "/apis/traefik.io/v1alpha1/namespaces/git/ingressroutetcps/git-ssh-internal";
const EXTERNAL: &str = "/apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-external";
const SERVICE: &str = "/api/v1/namespaces/git/services/forgejo";
const SSH_SERVICE: &str = "/api/v1/namespaces/git/services/forgejo-ssh";
const EXPOSURE: &str = "/apis/homie.twistedminds.ru/v1alpha1/namespaces/git/exposures/git";

/// The first pass over an Exposure with two routes: the finalizer, the
/// Service and the HTTPS route, the Service and the TCP route, a look for an
/// external route that is not there, the status.
const FIRST_PASS: [&str; 9] = [
    "PATCH /apis/homie.twistedminds.ru/v1alpha1/namespaces/git/exposures/git",
    "GET /api/v1/namespaces/git/services/forgejo",
    "GET /apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-web-internal",
    "PATCH /apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-web-internal",
    "GET /api/v1/namespaces/git/services/forgejo-ssh",
    "GET /apis/traefik.io/v1alpha1/namespaces/git/ingressroutetcps/git-ssh-internal",
    "PATCH /apis/traefik.io/v1alpha1/namespaces/git/ingressroutetcps/git-ssh-internal",
    "GET /apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-external",
    "PATCH /apis/homie.twistedminds.ru/v1alpha1/namespaces/git/exposures/git/status",
];

/// A context with both Services of the routes, and no event written.
async fn context(api: &FakeApi, config: homie::config::Config) -> (Arc<Context>, Caches) {
    let caches = Caches::served(api, &[service(), ssh_service()]);
    let ctx = context_on(config, api, &caches, false).await;
    (ctx, caches)
}

/// Hands the caches what the server holds of the Exposure, as the watches
/// would after a pass.
fn watched(caches: &mut Caches, api: &FakeApi) {
    for (kind, object) in [
        (Kind::Route, "git-internal"),
        (Kind::Route, "git-web-internal"),
        (Kind::TcpRoute, "git-ssh-internal"),
    ] {
        if let Some(object) = api.get(kind, "git", object) {
            if kind == Kind::TcpRoute {
                caches.tcp_route(object);
            } else {
                caches.route(object);
            }
        }
    }
}

/// The spec of the Exposure as the server holds it, changed, one generation
/// later.
fn changed(api: &FakeApi, edit: impl FnOnce(&mut Exposure)) -> Exposure {
    let mut next = held(api);
    edit(&mut next);
    next.meta_mut().generation = Some(next.meta().generation.unwrap_or_default() + 1);
    stored(api, &next);
    next
}

#[tokio::test]
async fn a_new_exposure_with_routes_gets_one_object_per_route_and_a_line_per_route() {
    let api = FakeApi::start().await;
    let exposure = exposure_with_routes(&[HOST], &[]);
    stored(&api, &exposure);
    let (ctx, _) = context(&api, config_with_tcp(None)).await;

    let again = pass(&ctx, &exposure).await;
    assert_eq!(again.after, Some(Duration::from_secs(600)));
    let sent = api.sent();
    assert_eq!(requests(&sent), FIRST_PASS.map(str::to_owned));

    // The HTTPS route is what the one route of a shorthand Exposure is,
    // under the name of the route.
    let applied = &sent[3].body;
    assert_eq!(applied["kind"], "IngressRoute");
    assert_eq!(applied["metadata"]["name"], "git-web-internal");
    assert_eq!(applied["metadata"]["labels"][LABEL_MANAGED_BY], "homie");
    assert_eq!(applied["metadata"]["labels"][LABEL_SCOPE], "internal");
    assert_eq!(
        applied["metadata"]["annotations"][ANNOTATION_OWNER],
        "home-1/git/git/uid-1"
    );
    assert_eq!(
        applied["metadata"]["ownerReferences"][0]["name"], "git",
        "the object is collected with its Exposure"
    );
    assert_eq!(
        applied["spec"],
        json!({
            "entryPoints": ["private"],
            "routes": [{
                "kind": "Rule",
                "match": "Host(`git.example.com`)",
                "services": [{ "kind": "Service", "name": "forgejo", "port": 3000 }],
            }],
            "tls": { "certResolver": "internal-ca" },
        })
    );

    // The TCP route takes every connection of its entry point, and
    // terminates no TLS.
    let applied = &sent[6].body;
    assert_eq!(applied["apiVersion"], "traefik.io/v1alpha1");
    assert_eq!(applied["kind"], "IngressRouteTCP");
    assert_eq!(applied["metadata"]["name"], "git-ssh-internal");
    assert_eq!(applied["metadata"]["labels"][LABEL_MANAGED_BY], "homie");
    assert_eq!(
        applied["metadata"]["annotations"][ANNOTATION_OWNER],
        "home-1/git/git/uid-1"
    );
    assert_eq!(
        applied["spec"],
        json!({
            "entryPoints": ["ssh"],
            "routes": [{
                "match": "HostSNI(`*`)",
                "services": [{ "name": "forgejo-ssh", "port": 22 }],
            }],
        })
    );
    for applied in [&sent[3].body, &sent[6].body] {
        assert!(applied["metadata"].get("resourceVersion").is_none());
    }

    // One line per route, in the order of the spec, and the condition says
    // what the routes come to.
    let status = status(&api);
    assert_eq!(
        sent[8].body["status"]["routes"].as_array().unwrap().len(),
        2
    );
    let line = route_status(&status, "web");
    assert_eq!(
        (line.protocol, line.port, line.ready),
        (Protocol::Https, 443, true)
    );
    assert_eq!(line.reason, reason::APPLIED);
    let line = route_status(&status, "ssh");
    assert_eq!(
        (line.protocol, line.port, line.ready),
        (Protocol::Tcp, 22, true)
    );
    assert_eq!(line.reason, reason::APPLIED);
    let internal = condition(&status, "InternalRouteReady");
    assert_eq!(
        (internal.status.as_str(), internal.reason.as_str()),
        ("True", reason::ALL_READY)
    );
    assert!(
        internal.message.starts_with("every route is ready: "),
        "{}",
        internal.message
    );
}

#[tokio::test]
async fn the_order_of_the_list_changes_nothing() {
    let api = FakeApi::start().await;
    let mut exposure = exposure_with_routes(&[HOST], &[]);
    exposure.spec.routes.as_mut().unwrap().reverse();
    stored(&api, &exposure);
    let (ctx, _) = context(&api, config_with_tcp(None)).await;
    pass(&ctx, &exposure).await;

    // The same objects, whoever comes first.
    let web = route_object(&api, Kind::Route, "web", "internal").unwrap();
    assert_eq!(web["spec"]["entryPoints"], json!(["private"]));
    assert_eq!(web["spec"]["routes"][0]["services"][0]["port"], json!(3000));
    let ssh = route_object(&api, Kind::TcpRoute, "ssh", "internal").unwrap();
    assert_eq!(ssh["spec"]["entryPoints"], json!(["ssh"]));
    assert_eq!(
        ssh["spec"]["routes"][0]["services"][0]["name"],
        json!("forgejo-ssh")
    );
    // The lines follow the spec.
    let status = status(&api);
    let names = status
        .routes
        .iter()
        .map(|route| route.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["ssh", "web"]);
    let wire = requests(&api.sent());
    let ssh_at = wire
        .iter()
        .position(|line| line.starts_with("PATCH") && line.contains("routetcps"))
        .unwrap();
    let web_at = wire
        .iter()
        .position(|line| line.starts_with("PATCH") && line.ends_with("git-web-internal"))
        .unwrap();
    assert!(
        ssh_at < web_at,
        "the TCP route comes first, as in the spec: {wire:?}"
    );
}

#[tokio::test]
async fn a_second_pass_writes_nothing() {
    let api = FakeApi::start().await;
    stored(&api, &exposure_with_routes(&[HOST], &[]));
    let (ctx, _) = context(&api, config_with_tcp(None)).await;
    pass(&ctx, &held(&api)).await;
    api.clear_sent();
    let again = pass(&ctx, &held(&api)).await;
    assert_eq!(
        requests(&api.sent()),
        [
            format!("GET {SERVICE}"),
            format!("GET {WEB}"),
            format!("GET {SSH_SERVICE}"),
            format!("GET {SSH}"),
            format!("GET {EXTERNAL}")
        ]
    );
    assert_eq!(again.after, Some(Duration::from_secs(600)));
}

#[tokio::test]
async fn a_route_taken_out_of_the_spec_loses_its_object_and_the_others_stay() {
    let api = FakeApi::start().await;
    stored(&api, &exposure_with_routes(&[HOST], &[]));
    let (ctx, mut caches) = context(&api, config_with_tcp(None)).await;
    pass(&ctx, &held(&api)).await;
    let web_before = route_object(&api, Kind::Route, "web", "internal").unwrap();
    watched(&mut caches, &api);

    let next = changed(&api, |next| next.spec.routes = Some(vec![web()]));
    api.clear_sent();
    pass(&ctx, &next).await;

    let wire = requests(&api.sent());
    // The route that stays is read; the publication that is off is looked
    // for; what no spec names any more is found in the cache and goes.
    assert_eq!(
        wire,
        [
            format!("GET {SERVICE}"),
            format!("GET {WEB}"),
            format!("GET {EXTERNAL}"),
            format!("GET {SSH}"),
            format!("DELETE {SSH}"),
            format!("PATCH {EXPOSURE}/status"),
        ]
    );
    assert!(route_object(&api, Kind::TcpRoute, "ssh", "internal").is_none());
    // The route that stays is read, and not written again.
    let web_after = route_object(&api, Kind::Route, "web", "internal").unwrap();
    assert_eq!(
        web_after["metadata"]["resourceVersion"],
        web_before["metadata"]["resourceVersion"]
    );
    let status = status(&api);
    assert_eq!(status.routes.len(), 1, "{:?}", status.routes);
    assert!(route_status(&status, "web").ready);
    assert_eq!(condition(&status, "InternalRouteReady").status, "True");
}

#[tokio::test]
async fn a_route_whose_port_no_entry_point_of_the_site_serves_is_not_configured() {
    let api = FakeApi::start().await;
    stored(&api, &exposure_with_routes(&[HOST], &[]));
    // The site lists no TCP port.
    let (ctx, _) = context(&api, config(None)).await;
    pass(&ctx, &held(&api)).await;

    // The object of before, if there was one, is looked for; nothing is applied.
    assert!(
        !requests(&api.sent())
            .iter()
            .any(|line| line.starts_with("PATCH") && line.contains("routetcps"))
    );
    let status = status(&api);
    let line = route_status(&status, "ssh");
    assert_eq!(
        (line.ready, line.reason.as_str()),
        (false, reason::NOT_CONFIGURED)
    );
    assert_eq!(
        line.message,
        "no entry point of the site serves TCP port 22"
    );
    assert!(route_status(&status, "web").ready);
    let internal = condition(&status, "InternalRouteReady");
    assert_eq!(
        (internal.status.as_str(), internal.reason.as_str()),
        ("False", reason::NOT_CONFIGURED)
    );
}

#[tokio::test]
async fn a_route_whose_service_is_missing_says_so_and_the_others_are_published() {
    let api = FakeApi::start().await;
    stored(&api, &exposure_with_routes(&[HOST], &[]));
    let caches = Caches::served(&api, &[service()]);
    let ctx = context_on(config_with_tcp(None), &api, &caches, false).await;
    pass(&ctx, &held(&api)).await;

    let status = status(&api);
    let line = route_status(&status, "ssh");
    assert_eq!(
        (line.ready, line.reason.as_str()),
        (false, reason::SERVICE_NOT_FOUND)
    );
    assert!(route_object(&api, Kind::TcpRoute, "ssh", "internal").is_none());
    assert!(route_status(&status, "web").ready);
    assert!(route_object(&api, Kind::Route, "web", "internal").is_some());
    let internal = condition(&status, "InternalRouteReady");
    assert_eq!(
        (internal.status.as_str(), internal.reason.as_str()),
        ("False", reason::SERVICE_NOT_FOUND)
    );
}

#[tokio::test]
async fn an_object_of_another_exposure_at_the_name_of_a_route_is_a_conflict_of_the_name() {
    // Exposure `git` has a route `ssh`: its object is `git-ssh-internal`,
    // which another Exposure of the namespace happens to have made.
    let api = FakeApi::start().await;
    let theirs = json!({
        "apiVersion": "traefik.io/v1alpha1",
        "kind": "IngressRouteTCP",
        "metadata": {
            "name": "git-ssh-internal",
            "namespace": "git",
            "uid": "route-uid",
            "labels": { LABEL_MANAGED_BY: MANAGED_BY, LABEL_SCOPE: "internal" },
            "annotations": { ANNOTATION_OWNER: "home-1/git/git-ssh/uid-9" },
        },
        "spec": { "entryPoints": ["ssh"], "routes": [] },
    });
    api.put(Kind::TcpRoute, "git", "git-ssh-internal", theirs.clone());
    let mut caches = Caches::served(&api, &[service(), ssh_service()]);
    caches.tcp_route(theirs.clone());
    let ctx = context_on(config_with_tcp(None), &api, &caches, false).await;
    stored(&api, &exposure_with_routes(&[HOST], &[]));
    pass(&ctx, &held(&api)).await;

    // Nothing is applied over it, and it is not removed either.
    let to_it = requests(&api.sent())
        .into_iter()
        .filter(|line| line.ends_with("git-ssh-internal") && !line.starts_with("GET"))
        .collect::<Vec<_>>();
    assert!(
        to_it.is_empty(),
        "nothing is applied over it, and it is not removed: {to_it:?}"
    );
    assert_eq!(
        api.get(Kind::TcpRoute, "git", "git-ssh-internal"),
        Some(theirs)
    );
    let status = status(&api);
    let line = route_status(&status, "ssh");
    assert_eq!(
        (line.ready, line.reason.as_str()),
        (false, reason::OBJECT_NAME_CONFLICT)
    );
    assert!(route_status(&status, "web").ready);
    let internal = condition(&status, "InternalRouteReady");
    assert_eq!(
        (internal.status.as_str(), internal.reason.as_str()),
        ("False", reason::OBJECT_NAME_CONFLICT)
    );
}

#[tokio::test]
async fn from_the_shorthand_to_routes_and_back() {
    let api = FakeApi::start().await;
    let (ctx, mut caches) = context(&api, config_with_tcp(None)).await;
    stored(&api, &exposure(&[HOST], &[]));
    pass(&ctx, &held(&api)).await;
    assert!(route(&api).is_some());
    watched(&mut caches, &api);

    // To several routes: the object of before goes.
    let next = changed(&api, |next| {
        next.spec.service_ref = None;
        next.spec.routes = Some(vec![web(), ssh()]);
    });
    api.clear_sent();
    pass(&ctx, &next).await;
    let wire = requests(&api.sent());
    assert!(
        wire.contains(
            &"DELETE /apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-internal"
                .to_owned()
        ),
        "{wire:?}"
    );
    assert!(route(&api).is_none());
    assert!(route_object(&api, Kind::Route, "web", "internal").is_some());
    assert!(route_object(&api, Kind::TcpRoute, "ssh", "internal").is_some());
    assert_eq!(status(&api).routes.len(), 2);
    watched(&mut caches, &api);

    // And back: both objects go, the one of the shorthand comes.
    let back = changed(&api, |back| {
        back.spec.routes = None;
        back.spec.service_ref = Some(ServiceRef {
            name: "forgejo".to_owned(),
            port: 3000,
        });
    });
    api.clear_sent();
    pass(&ctx, &back).await;
    let wire = requests(&api.sent());
    assert!(wire.contains(&format!("DELETE {WEB}")), "{wire:?}");
    assert!(wire.contains(&format!("DELETE {SSH}")), "{wire:?}");
    assert!(route(&api).is_some());
    assert!(route_object(&api, Kind::Route, "web", "internal").is_none());
    assert!(route_object(&api, Kind::TcpRoute, "ssh", "internal").is_none());
    // The lines of the routes are gone from the status.
    assert!(status(&api).routes.is_empty());
    assert_eq!(
        condition(&status(&api), "InternalRouteReady").reason,
        reason::APPLIED
    );
}

#[tokio::test]
async fn turning_the_internal_publication_off_removes_every_route() {
    let api = FakeApi::start().await;
    let (ctx, mut caches) = context(&api, config_with_tcp(None)).await;
    stored(&api, &exposure_with_routes(&[HOST], &[]));
    pass(&ctx, &held(&api)).await;
    watched(&mut caches, &api);

    let off = changed(&api, |off| {
        off.spec.internal.enabled = false;
        off.spec.internal.hostnames.clear();
        off.spec.external.enabled = true;
        off.spec.external.hostnames = vec![homie::api::SpecHostname::new(HOST)];
    });
    api.clear_sent();
    pass(&ctx, &off).await;

    let wire = requests(&api.sent());
    assert!(wire.contains(&format!("DELETE {WEB}")), "{wire:?}");
    assert!(wire.contains(&format!("DELETE {SSH}")), "{wire:?}");
    let status = status(&api);
    assert_eq!(
        condition(&status, "InternalRouteReady").reason,
        reason::DISABLED
    );
    // The public publication is as restricted as for any Exposure.
    assert_eq!(
        condition(&status, "ExternalRouteReady").reason,
        reason::EXTERNAL_UNAVAILABLE
    );
    assert!(status.routes.is_empty());
}

#[tokio::test]
async fn the_external_publication_of_routes_makes_no_object() {
    let api = FakeApi::start().await;
    let (ctx, _) = context(&api, config_with_tcp(None)).await;
    stored(&api, &exposure_with_routes(&[HOST], &[HOST]));
    pass(&ctx, &held(&api)).await;

    let names = api
        .sent()
        .iter()
        .filter(|sent| sent.method == "PATCH")
        .map(|sent| sent.path.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            EXPOSURE.to_owned(),
            WEB.to_owned(),
            SSH.to_owned(),
            format!("{EXPOSURE}/status"),
        ]
    );
}
