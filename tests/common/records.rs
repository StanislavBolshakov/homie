//! What a pass needs to exercise the DNS step: an API server that is not
//! one, a router stand-in with the provider of MikroTik, and the context of
//! a pass.

use std::sync::Arc;

use homie::api::{Exposure, ExposureStatus, PublishedName};
use homie::controller::Context;
use homie::controller::events::Emitter;
use homie::model::Hostname;
use homie::providers::{Dns, route};
use k8s_openapi::api::core::v1::Service;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;
use kube::Resource;
use kube::core::DynamicObject;
use kube::runtime::reflector::store::Writer;
use kube::runtime::watcher::Event;
use serde_json::json;

use super::fake_api::FakeApi;
use super::mikrotik::Lab as RouterLab;
use super::pass::{self, condition, exposure, held, service, status, stored};
use super::router::Router;

/// The internal VIP of the configuration of the tests.
pub const VIP: &str = "127.0.0.1";

/// An API server that is not one, a router stand-in, and the context of a pass.
pub struct Rig {
    /// The API server.
    pub api: FakeApi,
    /// The router stand-in.
    pub router: Router,
    /// The context of a pass.
    pub ctx: Arc<Context>,
    /// Every Exposure the controller knows.
    pub known: Writer<Exposure>,
    /// Every route the controller knows, ours and the others.
    pub routes: Writer<DynamicObject>,
}

impl Rig {
    /// With the provider of the router when `provider` is set, with the
    /// events written when `events` is, and with the `readiness` section
    /// when `readiness` has one.
    pub async fn start(provider: bool, events: bool, readiness: Option<&str>) -> Self {
        Self::with_router(
            RouterLab::shared().router().await,
            provider,
            events,
            readiness,
        )
        .await
    }

    /// The same, around a router the test started and keeps a copy of.
    pub async fn with_router(
        router: Router,
        provider: bool,
        events: bool,
        readiness: Option<&str>,
    ) -> Self {
        let dns = if provider {
            vec![Dns::MikroTik(Arc::new(
                RouterLab::shared().provider(&router, 5),
            ))]
        } else {
            Vec::new()
        };
        let mut rig = Self::with_dns(dns, events, readiness).await;
        rig.router = router;
        rig
    }

    /// The same, with the DNS providers the test gives, and no router.
    pub async fn with_dns(dns: Vec<Dns>, events: bool, readiness: Option<&str>) -> Self {
        let api = FakeApi::start().await;
        let routes = route::kube::api_resource();
        let mut services = Writer::<Service>::new(());
        services.apply_watcher_event(&Event::Apply(service()));
        let known = Writer::<Exposure>::new(());
        let routes_cache = Writer::<DynamicObject>::new(routes.clone());
        let emitter = if events {
            Emitter::new(api.client(), Some("homie-test".to_owned()))
        } else {
            Emitter::off()
        };
        let config = pass::config(readiness);
        let prober = config.readiness.as_ref().map(|readiness| {
            homie::readiness::Prober::new(readiness, homie::renderer::traefik::UNROUTED)
                .expect("the trust store of the check")
        });
        let ctx = Arc::new(Context::new(
            config,
            api.client(),
            routes.clone(),
            known.as_reader(),
            routes_cache.as_reader(),
            services.as_reader(),
            prober,
            dns,
            emitter,
        ));
        stored(&api, &exposure(&[pass::HOST], &[]));
        // A router the test did not give is one nobody talks to.
        let router = RouterLab::shared().router().await;
        Self {
            api,
            router,
            ctx,
            known,
            routes: routes_cache,
        }
    }

    /// The Exposure as the watch hands it on after its spec changed: with
    /// the status of the pass before, one generation later.
    pub fn changed(&self, edit: impl FnOnce(&mut Exposure)) -> Exposure {
        let mut next = held(&self.api);
        edit(&mut next);
        next.meta_mut().generation = Some(next.meta_mut().generation.unwrap_or_default() + 1);
        stored(&self.api, &next);
        next
    }

    /// The status the server holds.
    pub fn status(&self) -> ExposureStatus {
        status(&self.api)
    }

    /// The condition of the router: status, reason, message.
    pub fn router_condition(&self) -> (String, String, String) {
        shape(condition(&self.status(), "MikroTikReady"))
    }

    /// The events that were sent: type, reason, note.
    pub fn events(&self) -> Vec<(String, String, String)> {
        self.api
            .sent()
            .iter()
            .filter(|sent| sent.method == "POST")
            .map(|sent| {
                (
                    sent.body["type"].as_str().unwrap_or("").to_owned(),
                    sent.body["reason"].as_str().unwrap_or("").to_owned(),
                    sent.body["note"].as_str().unwrap_or("").to_owned(),
                )
            })
            .collect()
    }

    /// The Exposure as the server holds it, with a deletion under way.
    pub fn deleting(&self) -> Exposure {
        let mut deleting = held(&self.api);
        deleting.meta_mut().deletion_timestamp =
            Some(serde_json::from_value(json!("2026-01-01T00:00:01Z")).expect("a time"));
        stored(&self.api, &deleting);
        deleting
    }
}

/// A name the status says is published inside.
pub fn internal(hostname: &str) -> PublishedName {
    PublishedName::internal(&Hostname::parse(hostname).expect("a hostname"))
}

/// A condition as three strings: status, reason, message.
pub fn shape(condition: &Condition) -> (String, String, String) {
    (
        condition.status.clone(),
        condition.reason.clone(),
        condition.message.clone(),
    )
}

/// The marker of the Exposure `git/git` on a record.
pub fn marker() -> String {
    "homie/owner=home-1/git/git/uid-1".to_owned()
}
