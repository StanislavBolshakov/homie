//! What a pass needs to exercise the DNS step: an API server that is not
//! one, a router stand-in with the provider of MikroTik, and the context of
//! a pass.

use std::sync::Arc;

use homie::api::{Exposure, ExposureStatus, PublishedName};
use homie::controller::Context;
use homie::controller::events::Emitter;
use homie::model::Hostname;
use homie::providers::Dns;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;
use kube::Resource;
use kube::core::DynamicObject;
use kube::runtime::reflector::store::Writer;
use serde_json::json;

use super::fake_api::FakeApi;
use super::mikrotik::Lab as RouterLab;
use super::pass::{
    self, condition, exposure, exposure_with_routes, held, service, ssh_service, status, stored,
};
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
    /// Every TCP route the controller knows, ours and the others.
    pub tcp_routes: Writer<DynamicObject>,
}

impl Rig {
    /// With the provider of the router when `provider` is set, with the
    /// events written when `events` is, and with the `readiness` section
    /// when `readiness` has one.
    pub async fn start(provider: bool, events: bool, readiness: Option<&str>) -> Self {
        Self::around(
            RouterLab::shared().router().await,
            provider,
            events,
            readiness,
            false,
        )
        .await
    }

    /// The same, for an Exposure with several routes: the site serves TCP on
    /// 22, and the Services of both routes are on the server.
    pub async fn start_routes(provider: bool, events: bool, readiness: Option<&str>) -> Self {
        Self::around(
            RouterLab::shared().router().await,
            provider,
            events,
            readiness,
            true,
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
        Self::around(router, provider, events, readiness, false).await
    }

    async fn around(
        router: Router,
        provider: bool,
        events: bool,
        readiness: Option<&str>,
        routes: bool,
    ) -> Self {
        let dns = if provider {
            vec![Dns::MikroTik(Arc::new(
                RouterLab::shared().provider(&router, 5),
            ))]
        } else {
            Vec::new()
        };
        let mut rig = if routes {
            Self::with_routes(dns, events, readiness).await
        } else {
            Self::with_dns(dns, events, readiness).await
        };
        rig.router = router;
        rig
    }

    /// The same, with the DNS providers the test gives, and no router.
    pub async fn with_dns(dns: Vec<Dns>, events: bool, readiness: Option<&str>) -> Self {
        Self::built(
            dns,
            events,
            pass::config(readiness),
            &[service()],
            exposure(&[pass::HOST], &[]),
        )
        .await
    }

    /// For an Exposure with several routes ([`pass::exposure_with_routes`]):
    /// the site serves TCP on 22, and the Services of both routes are on the
    /// server. The Exposure is stored as the shorthand one is.
    pub async fn with_routes(dns: Vec<Dns>, events: bool, readiness: Option<&str>) -> Self {
        Self::built(
            dns,
            events,
            pass::config_with_tcp(readiness),
            &[service(), ssh_service()],
            exposure_with_routes(&[pass::HOST], &[]),
        )
        .await
    }

    async fn built(
        dns: Vec<Dns>,
        events: bool,
        config: homie::config::Config,
        services: &[k8s_openapi::api::core::v1::Service],
        exposure: Exposure,
    ) -> Self {
        let api = FakeApi::start().await;
        let caches = pass::Caches::served(&api, services);
        let emitter = if events {
            Emitter::new(api.client(), Some("homie-test".to_owned()), false)
        } else {
            Emitter::off()
        };
        let ctx = pass::wired(config, &api, &caches, dns, emitter).await;
        stored(&api, &exposure);
        // A router the test did not give is one nobody talks to.
        let router = RouterLab::shared().router().await;
        let pass::Caches {
            exposures: known,
            routes,
            tcp_routes,
            ..
        } = caches;
        Self {
            api,
            router,
            ctx,
            known,
            routes,
            tcp_routes,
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
