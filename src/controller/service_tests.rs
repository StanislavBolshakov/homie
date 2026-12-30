use kube::Resource;
use kube::runtime::reflector::store::Writer;
use serde_json::json;

use crate::api::conditions::reason;
use crate::api::{Exposure, ExposureSpec, Publication, ServiceRef, SpecHostname, to_model};
use crate::config::Config;
use crate::controller::context::Context;
use crate::controller::service;
use crate::providers::route;

/// A context whose API server is an address nothing listens on: every read
/// fails at once.
fn unreachable() -> Context {
    let config: Config = serde_saphyr::from_str(
        "clusterId: home-1\ninternalVip: 192.0.2.10\nroutes: { entryPoints: { internal: private, external: public } }\n",
    )
    .expect("the configuration parses");
    let resource = route::kube::api_resource();
    let tcp_resource = route::kube::tcp_api_resource();
    let client = kube::Client::try_from(kube::Config::new(
        "http://127.0.0.1:9".parse().expect("an address"),
    ))
    .expect("a client");
    Context::new(
        config,
        client,
        resource.clone(),
        tcp_resource.clone(),
        Writer::<Exposure>::new(()).as_reader(),
        Writer::<kube::core::DynamicObject>::new(resource).as_reader(),
        Writer::<kube::core::DynamicObject>::new(tcp_resource).as_reader(),
        None,
        Vec::new(),
        crate::controller::events::Emitter::off(),
    )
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

#[test]
fn a_service_with_the_port_is_found() {
    assert!(service::carries(&service_on_port(3000), &service(), "git").is_ok());
}

#[test]
fn a_port_the_service_does_not_have_is_a_state_and_not_a_retry() {
    let refused = service::carries(&service_on_port(22), &service(), "git")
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
    // The API server cannot be reached: the read fails, and the next pass
    // may find the Service there.
    let ctx = unreachable();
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

#[test]
fn the_port_counts_on_any_protocol_and_only_as_a_port() {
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
    assert!(
        service::carries(&both, &service(), "git").is_ok(),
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
    let refused =
        service::carries(&only_target, &service(), "git").expect_err("3000 is a targetPort alone");
    assert!(!refused.retry);
    assert!(matches!(
        refused.state,
        crate::api::PartState::Failed {
            reason: reason::PORT_NOT_FOUND,
            ..
        }
    ));
}
