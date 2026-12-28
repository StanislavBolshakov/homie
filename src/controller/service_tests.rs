use kube::Resource;
use kube::runtime::reflector::store::Writer;
use kube::runtime::watcher::Event;
use serde_json::json;

use crate::api::conditions::reason;
use crate::api::{Exposure, ExposureSpec, Publication, ServiceRef, SpecHostname, to_model};
use crate::config::Config;
use crate::controller::context::Context;
use crate::controller::service;
use crate::providers::route;

fn context(client: kube::Client, cached: Option<k8s_openapi::api::core::v1::Service>) -> Context {
    let config: Config = serde_saphyr::from_str(
        "clusterId: home-1\ninternalVip: 192.0.2.10\nroutes: { entryPoints: { internal: private, external: public } }\n",
    )
    .expect("the configuration parses");
    let resource = route::kube::api_resource();
    let tcp_resource = route::kube::tcp_api_resource();
    let mut services = Writer::new(());
    if let Some(service) = cached
        && let Ok(service) =
            serde_json::from_value(serde_json::to_value(&service).expect("the Service is JSON"))
    {
        services.apply_watcher_event(&Event::Apply(service));
    }
    Context::new(
        config,
        client,
        resource.clone(),
        tcp_resource.clone(),
        Writer::<Exposure>::new(()).as_reader(),
        Writer::<kube::core::DynamicObject>::new(resource).as_reader(),
        Writer::<kube::core::DynamicObject>::new(tcp_resource).as_reader(),
        services.as_reader(),
        None,
        Vec::new(),
        crate::controller::events::Emitter::off(),
    )
}

/// The client of a test that reads nothing: the reads fail at once.
fn unreachable() -> kube::Client {
    kube::Client::try_from(kube::Config::new(
        "http://127.0.0.1:9".parse().expect("an address"),
    ))
    .expect("a client")
}

fn service() -> crate::model::Service {
    let mut exposure = Exposure::new(
        "git",
        ExposureSpec {
            service_ref: Some(ServiceRef {
                name: "forgejo".to_owned(),
                port: 3000,
            }),
            address: None,
            addresses: None,
            routes: None,
            internal: Publication {
                enabled: true,
                hostnames: vec![SpecHostname::new("git.example.com")],
            },
            external: Publication::default(),
        },
    );
    exposure.meta_mut().namespace = Some("git".to_owned());
    exposure.meta_mut().uid = Some("uid-1".to_owned());
    to_model(&exposure, "home-1")
        .expect("the model is built")
        .target
        .service()
        .cloned()
        .expect("the Exposure names a Service")
}

fn service_on_port(port: i32) -> k8s_openapi::api::core::v1::Service {
    serde_json::from_value(json!({
        "apiVersion": "v1",
        "kind": "Service",
        "metadata": { "name": "forgejo", "namespace": "git" },
        "spec": { "ports": [{ "port": port }] },
    }))
    .expect("a Service")
}

#[tokio::test]
async fn a_service_in_the_cache_with_the_port_is_found() {
    let ctx = context(unreachable(), Some(service_on_port(3000)));
    assert!(service::check(&ctx, &service(), "git").await.is_ok());
}

#[tokio::test]
async fn a_port_the_service_does_not_have_is_a_state_and_not_a_retry() {
    let ctx = context(unreachable(), Some(service_on_port(22)));
    let refused = service::check(&ctx, &service(), "git")
        .await
        .expect_err("the port is not there");
    assert!(!refused.retry, "a missing port is a state of the spec");
    assert!(
        matches!(
            refused.state,
            crate::api::PartState::Failed {
                reason: reason::PORT_NOT_FOUND,
                ..
            }
        ),
        "{}",
        reason::PORT_NOT_FOUND
    );
}

#[tokio::test]
async fn a_service_that_cannot_be_read_is_a_retry() {
    // No cache, and an address nothing listens on: the read fails, and the
    // next pass may find the Service there.
    let ctx = context(unreachable(), None);
    let refused = service::check(&ctx, &service(), "git")
        .await
        .expect_err("the API server is not there");
    assert!(refused.retry, "a failed read is retried, not kept");
    assert!(
        matches!(
            refused.state,
            crate::api::PartState::Failed {
                reason: reason::FAILED,
                ..
            }
        ),
        "{}",
        reason::FAILED
    );
}

#[tokio::test]
async fn the_port_counts_on_any_protocol_and_only_as_a_port() {
    // The same number on TCP and UDP: one of them is enough. The check asks
    // for `port`, and `targetPort` of another entry is not one.
    let both = serde_json::from_value::<k8s_openapi::api::core::v1::Service>(json!({
        "apiVersion": "v1",
        "kind": "Service",
        "metadata": { "name": "forgejo", "namespace": "git" },
        "spec": {
            "ports": [
                { "port": 3000, "protocol": "TCP", "targetPort": 8300 },
                { "port": 3000, "protocol": "UDP", "targetPort": 3000 },
            ],
        },
    }))
    .expect("a Service");
    let ctx = context(unreachable(), Some(both));
    assert!(
        service::check(&ctx, &service(), "git").await.is_ok(),
        "the port is there, on TCP or on UDP"
    );

    // The number only as a `targetPort`, of a port the Exposure does not
    // name, is not the port.
    let only_target = serde_json::from_value::<k8s_openapi::api::core::v1::Service>(json!({
        "apiVersion": "v1",
        "kind": "Service",
        "metadata": { "name": "forgejo", "namespace": "git" },
        "spec": { "ports": [{ "port": 80, "targetPort": 3000 }] },
    }))
    .expect("a Service");
    let ctx = context(unreachable(), Some(only_target));
    let refused = service::check(&ctx, &service(), "git")
        .await
        .expect_err("3000 is a targetPort alone");
    assert!(!refused.retry);
    assert!(matches!(
        refused.state,
        crate::api::PartState::Failed {
            reason: reason::PORT_NOT_FOUND,
            ..
        }
    ));
}
