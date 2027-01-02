//! What a pass of the controller needs: an Exposure, a Service, a context
//! wired to the fake API server.

use std::sync::Arc;

use k8s_openapi::api::core::v1::Service;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;
use kube::Resource;
use kube::core::DynamicObject;

use kube::runtime::reflector::store::Writer;
use kube::runtime::watcher::Event;
use serde_json::{Value, json};

use homie::api::{
    Exposure, ExposureSpec, Protocol, Publication, RouteStatus, ServiceRef, SpecHostname, SpecRoute,
};
use homie::config::Config;
use homie::controller::{Again, Context};
use homie::providers::route;
use homie::renderer::traefik;

use super::fake_api::{FakeApi, Kind, Sent};

/// The cluster of every owner identity in the tests.
pub const CLUSTER: &str = "home-1";
/// The hostname the Exposure publishes.
pub const HOST: &str = "git.example.com";

/// An Exposure `git/git` with several routes, on the ports given: `ssh` over
/// TCP on `tcp_port` and `web` over HTTPS on `https_port`.
pub fn exposure_with_routes_on(
    internal: &[&str],
    external: &[&str],
    tcp_port: u16,
    https_port: u16,
) -> Exposure {
    the_exposure(
        ExposureSpec {
            service_ref: None,
            address: None,
            addresses: None,
            routes: Some(vec![
                SpecRoute {
                    port: i32::from(https_port),
                    ..web()
                },
                SpecRoute {
                    port: i32::from(tcp_port),
                    ..ssh()
                },
            ]),
            internal: publication(internal),
            external: publication(external),
        },
        "git",
    )
}

/// The configuration, with the `readiness` section when `readiness` has one.
pub fn config(readiness: Option<&str>) -> Config {
    with_routes("", readiness)
}

/// The configuration, with TCP on 22 served by the entry point `ssh`.
pub fn config_with_tcp(readiness: Option<&str>) -> Config {
    with_routes(&tcp(22, "ssh"), readiness)
}

/// The configuration, with more lines inside the `routes` section.
pub fn config_with(more: &str, readiness: Option<&str>) -> Config {
    with_routes(more, readiness)
}

/// Lines of the `routes` section` that list one TCP port of the internal
/// publication, and the entry point that listens on it.
pub fn tcp(port: u16, entry_point: &str) -> String {
    format!("  tcp:\n    internal:\n      - {{ port: {port}, entryPoint: {entry_point} }}\n")
}

fn with_routes(more: &str, readiness: Option<&str>) -> Config {
    let text = format!(
        "clusterId: {CLUSTER}\ndriftIntervalSeconds: 600\ninternalVip: 127.0.0.1\nroutes:\n  entryPoints: {{ internal: private, external: public }}\n  tls: {{ internal: {{ resolver: internal-ca }} }}\n{more}{}",
        readiness.unwrap_or_default()
    );
    serde_saphyr::from_str(&text).expect("the configuration parses")
}

/// The Exposure `git/git`: `forgejo` on port 3000, published as told.
pub fn exposure(internal: &[&str], external: &[&str]) -> Exposure {
    the_exposure(
        ExposureSpec {
            service_ref: Some(ServiceRef {
                name: "forgejo".to_owned(),
                port: 3000,
            }),
            address: None,
            addresses: None,
            routes: None,
            internal: publication(internal),
            external: publication(external),
        },
        "git",
    )
}

/// The Exposure `git/git` with several routes: `web` over HTTPS on 443, behind
/// `forgejo` on 3000, and `ssh` over TCP on 22, behind `forgejo-ssh` on 22.
pub fn exposure_with_routes(internal: &[&str], external: &[&str]) -> Exposure {
    the_exposure(
        ExposureSpec {
            service_ref: None,
            address: None,
            addresses: None,
            routes: Some(vec![web(), ssh()]),
            internal: publication(internal),
            external: publication(external),
        },
        "git",
    )
}

/// The route `web`: HTTPS on 443, behind `forgejo` on 3000.
pub fn web() -> SpecRoute {
    SpecRoute {
        name: "web".to_owned(),
        protocol: Protocol::Https,
        port: 443,
        service_ref: ServiceRef {
            name: "forgejo".to_owned(),
            port: 3000,
        },
    }
}

/// The route `ssh`: TCP on 22, behind `forgejo-ssh` on 22.
pub fn ssh() -> SpecRoute {
    SpecRoute {
        name: "ssh".to_owned(),
        protocol: Protocol::Tcp,
        port: 22,
        service_ref: ServiceRef {
            name: "forgejo-ssh".to_owned(),
            port: 22,
        },
    }
}

fn the_exposure(spec: ExposureSpec, name: &str) -> Exposure {
    let mut exposure = Exposure::new(name, spec);
    exposure.meta_mut().namespace = Some("git".to_owned());
    exposure.meta_mut().uid = Some("uid-1".to_owned());
    exposure.meta_mut().generation = Some(1);
    exposure
}

fn publication(names: &[&str]) -> Publication {
    Publication {
        enabled: !names.is_empty(),
        hostnames: names
            .iter()
            .map(|hostname| SpecHostname::new(*hostname))
            .collect(),
    }
}

/// The Service `git/forgejo`, with ports 3000 and 22.
pub fn service() -> Service {
    let service = json!({
        "apiVersion": "v1",
        "kind": "Service",
        "metadata": { "name": "forgejo", "namespace": "git" },
        "spec": { "clusterIP": "192.0.2.96", "ports": [{ "port": 3000 }, { "port": 22 }] },
    });
    serde_json::from_value(service).expect("a Service")
}

/// The Service `git/forgejo-ssh`, with port 22.
pub fn ssh_service() -> Service {
    let service = json!({
        "apiVersion": "v1",
        "kind": "Service",
        "metadata": { "name": "forgejo-ssh", "namespace": "git" },
        "spec": { "clusterIP": "192.0.2.97", "ports": [{ "port": 22 }] },
    });
    serde_json::from_value(service).expect("a Service")
}

/// The stores of the caches, as the watches would fill them.
pub struct Caches {
    /// Every Exposure the controller knows.
    pub exposures: Writer<Exposure>,
    /// Every HTTPS route, ours and the others.
    pub routes: Writer<DynamicObject>,
    /// Every TCP route, ours and the others.
    pub tcp_routes: Writer<DynamicObject>,
}

impl Caches {
    /// Three empty stores.
    pub fn new() -> Self {
        Self {
            exposures: Writer::new(()),
            routes: Writer::new(route::kube::api_resource()),
            tcp_routes: Writer::new(route::kube::tcp_api_resource()),
        }
    }

    /// Three empty stores, with the Services given on the server of `api`, as
    /// the API server would hold them.
    pub fn served(api: &FakeApi, services: &[Service]) -> Self {
        for service in services {
            let namespace = service
                .metadata
                .namespace
                .clone()
                .expect("a namespace of the Service");
            let name = service
                .metadata
                .name
                .clone()
                .expect("a name of the Service");
            let object = serde_json::to_value(service).expect("the Service is JSON");
            api.put(Kind::Service, &namespace, &name, object);
        }
        Self::new()
    }

    /// Puts a route in the HTTPS cache, as a watch would hand it on.
    pub fn route(&mut self, object: Value) {
        let route: DynamicObject = serde_json::from_value(object).expect("a route");
        self.routes.apply_watcher_event(&Event::Apply(route));
    }

    /// Puts a route in the TCP cache, as a watch would hand it on.
    pub fn tcp_route(&mut self, object: Value) {
        let route: DynamicObject = serde_json::from_value(object).expect("a route");
        self.tcp_routes.apply_watcher_event(&Event::Apply(route));
    }

    /// Takes a route out of the HTTPS cache, as a watch would say it went.
    pub fn route_gone(&mut self, object: Value) {
        let route: DynamicObject = serde_json::from_value(object).expect("a route");
        self.routes.apply_watcher_event(&Event::Delete(route));
    }

    /// Takes a route out of the TCP cache, as a watch would say it went.
    pub fn tcp_route_gone(&mut self, object: Value) {
        let route: DynamicObject = serde_json::from_value(object).expect("a route");
        self.tcp_routes.apply_watcher_event(&Event::Delete(route));
    }

    /// An Exposure the controller knows, as a watch would hand it on.
    pub fn exposure(&mut self, exposure: &Exposure) {
        self.exposures
            .apply_watcher_event(&Event::Apply(exposure.clone()));
    }

    /// An Exposure the controller no longer knows, as a watch would say it
    /// went.
    pub fn exposure_gone(&mut self, exposure: &Exposure) {
        self.exposures
            .apply_watcher_event(&Event::Delete(exposure.clone()));
    }
}

/// The context of a pass. The Service is on the server when `stored` is set.
pub async fn context(config: Config, api: &FakeApi, stored: Option<Service>) -> Arc<Context> {
    let caches = Caches::served(api, &stored.into_iter().collect::<Vec<_>>());
    wired(
        config,
        api,
        &caches,
        Vec::new(),
        homie::controller::events::Emitter::off(),
    )
    .await
}

/// The context of a pass whose events are written to the server of the test.
/// The Service is on the server when `stored` is set.
pub async fn context_with_events(
    config: Config,
    api: &FakeApi,
    stored: Option<Service>,
) -> Arc<Context> {
    let caches = Caches::served(api, &stored.into_iter().collect::<Vec<_>>());
    wired(
        config,
        api,
        &caches,
        Vec::new(),
        homie::controller::events::Emitter::new(api.client(), None, false),
    )
    .await
}

/// The context of a pass on the caches the test filled. Its events are
/// written to the server of the test when `events` is set.
pub async fn context_on(
    config: Config,
    api: &FakeApi,
    caches: &Caches,
    events: bool,
) -> Arc<Context> {
    let emitter = if events {
        homie::controller::events::Emitter::new(api.client(), None, false)
    } else {
        homie::controller::events::Emitter::off()
    };
    wired(config, api, caches, Vec::new(), emitter).await
}

/// The context of a pass, on what the test gives.
pub async fn wired(
    config: Config,
    api: &FakeApi,
    caches: &Caches,
    dns: Vec<homie::providers::Dns>,
    events: homie::controller::events::Emitter,
) -> Arc<Context> {
    let prober = config.readiness.as_ref().map(|readiness| {
        homie::readiness::Prober::new(readiness, traefik::UNROUTED)
            .expect("the trust store of the check")
    });
    let routes = route::kube::api_resource();
    let tcp_routes = route::kube::tcp_api_resource();
    Arc::new(Context::new(
        config,
        api.client(),
        routes,
        tcp_routes,
        caches.exposures.as_reader(),
        caches.routes.as_reader(),
        caches.tcp_routes.as_reader(),
        prober,
        dns,
        events,
    ))
}

/// One pass. It must succeed. Tells when the controller wants the Exposure
/// again.
pub async fn pass(ctx: &Arc<Context>, exposure: &Exposure) -> Again {
    homie::controller::reconcile::pass(exposure, ctx)
        .await
        .expect("the pass succeeds")
}

/// Puts an Exposure on the server, as the API server would hold it.
pub fn stored(api: &FakeApi, exposure: &Exposure) {
    let object = serde_json::to_value(exposure).expect("the Exposure is JSON");
    api.put(
        Kind::Exposure,
        "git",
        exposure.metadata.name.as_deref().unwrap_or("git"),
        object,
    );
}

/// The Exposure `git/git` as the server holds it now.
pub fn held(api: &FakeApi) -> Exposure {
    let object = api
        .get(Kind::Exposure, "git", "git")
        .expect("the Exposure is held");
    serde_json::from_value(object).expect("the Exposure reads back")
}

/// The status the server holds.
pub fn status(api: &FakeApi) -> homie::api::ExposureStatus {
    held(api).status.expect("a status was written")
}

/// A condition of a status.
pub fn condition<'a>(status: &'a homie::api::ExposureStatus, kind: &str) -> &'a Condition {
    status
        .conditions
        .iter()
        .find(|condition| condition.type_ == kind)
        .expect("the condition is there")
}

/// The line of one route in the status.
pub fn route_status<'a>(status: &'a homie::api::ExposureStatus, name: &str) -> &'a RouteStatus {
    status
        .routes
        .iter()
        .find(|route| route.name == name)
        .unwrap_or_else(|| {
            panic!(
                "the status has a line for the route {name}: {:?}",
                status.routes
            )
        })
}

/// The route `git-internal` as the server holds it.
pub fn route(api: &FakeApi) -> Option<Value> {
    api.get(Kind::Route, "git", "git-internal")
}

/// The object of one route of the Exposure `git/git`, as the server holds it.
pub fn route_object(api: &FakeApi, kind: Kind, route: &str, scope: &str) -> Option<Value> {
    api.get(kind, "git", &format!("git-{route}-{scope}"))
}

/// `METHOD path`, for every request: the order, and nothing else.
pub fn requests(sent: &[Sent]) -> Vec<String> {
    sent.iter()
        .map(|sent| format!("{} {}", sent.method, sent.path))
        .collect()
}
