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

use homie::api::{Exposure, ExposureSpec, ExposureStatus, Publication, ServiceRef, SpecHostname};
use homie::config::Config;
use homie::controller::{Again, Context};
use homie::providers::route;
use homie::renderer::traefik;

use super::fake_api::{FakeApi, Kind, Sent};

/// The cluster of every owner identity in the tests.
pub const CLUSTER: &str = "home-1";
/// The hostname the Exposure publishes.
pub const HOST: &str = "git.example.com";

/// The configuration, with the `readiness` section when `readiness` has one.
pub fn config(readiness: Option<&str>) -> Config {
    let text = format!(
        "clusterId: {CLUSTER}\ndriftIntervalSeconds: 600\ninternalVip: 127.0.0.1\nroutes:\n  entryPoints: {{ internal: private, external: public }}\n  tls: {{ internal: {{ resolver: internal-ca }} }}\n{}",
        readiness.unwrap_or_default()
    );
    serde_saphyr::from_str(&text).expect("the configuration parses")
}

/// The Exposure `git/git`: `forgejo` on port 3000, published as told.
pub fn exposure(internal: &[&str], external: &[&str]) -> Exposure {
    let publication = |names: &[&str]| Publication {
        enabled: !names.is_empty(),
        hostnames: names
            .iter()
            .map(|hostname| SpecHostname::new(*hostname))
            .collect(),
    };
    let mut exposure = Exposure::new(
        "git",
        ExposureSpec {
            service_ref: Some(ServiceRef {
                name: "forgejo".to_owned(),
                port: 3000,
            }),
            address: None,
            addresses: None,
            internal: publication(internal),
            external: publication(external),
        },
    );
    exposure.meta_mut().namespace = Some("git".to_owned());
    exposure.meta_mut().uid = Some("uid-1".to_owned());
    exposure.meta_mut().generation = Some(1);
    exposure
}

/// The Service `git/forgejo`, with ports 3000 and 22.
pub fn service() -> Service {
    serde_json::from_value(json!({
        "apiVersion": "v1",
        "kind": "Service",
        "metadata": { "name": "forgejo", "namespace": "git" },
        "spec": { "clusterIP": "192.0.2.96", "ports": [{ "port": 3000 }, { "port": 22 }] },
    }))
    .expect("a Service")
}

/// The context of a pass. The Service is in the cache when `cached` is set.
pub async fn context(config: Config, api: &FakeApi, cached: Option<Service>) -> Arc<Context> {
    wired(
        config,
        api,
        cached,
        homie::controller::events::Emitter::off(),
    )
    .await
}

/// The context of a pass whose events are written to the server of the test.
pub async fn context_with_events(
    config: Config,
    api: &FakeApi,
    cached: Option<Service>,
) -> Arc<Context> {
    wired(
        config,
        api,
        cached,
        homie::controller::events::Emitter::new(api.client(), None),
    )
    .await
}

async fn wired(
    config: Config,
    api: &FakeApi,
    cached: Option<Service>,
    events: homie::controller::events::Emitter,
) -> Arc<Context> {
    let prober = config.readiness.as_ref().map(|readiness| {
        homie::readiness::Prober::new(readiness, traefik::UNROUTED)
            .expect("the trust store of the check")
    });
    let routes = route::kube::api_resource();
    let mut services = Writer::<Service>::new(());
    if let Some(service) = &cached {
        services.apply_watcher_event(&Event::Apply(service.clone()));
    }
    Arc::new(Context::new(
        config,
        api.client(),
        routes.clone(),
        Writer::<Exposure>::new(()).as_reader(),
        Writer::<DynamicObject>::new(routes).as_reader(),
        services.as_reader(),
        prober,
        Vec::new(),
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
    api.put(Kind::Exposure, "git", "git", object);
}

/// The Exposure `git/git` as the server holds it now.
pub fn held(api: &FakeApi) -> Exposure {
    let object = api
        .get(Kind::Exposure, "git", "git")
        .expect("the Exposure is held");
    serde_json::from_value(object).expect("the Exposure reads back")
}

/// The status the server holds.
pub fn status(api: &FakeApi) -> ExposureStatus {
    held(api).status.expect("a status was written")
}

/// A condition of a status.
pub fn condition<'a>(status: &'a ExposureStatus, kind: &str) -> &'a Condition {
    status
        .conditions
        .iter()
        .find(|condition| condition.type_ == kind)
        .expect("the condition is there")
}

/// The route `git-internal` as the server holds it.
pub fn route(api: &FakeApi) -> Option<Value> {
    api.get(Kind::Route, "git", "git-internal")
}

/// `METHOD path`, for every request: the order, and nothing else.
pub fn requests(sent: &[Sent]) -> Vec<String> {
    sent.iter()
        .map(|sent| format!("{} {}", sent.method, sent.path))
        .collect()
}
