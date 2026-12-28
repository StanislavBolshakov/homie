use std::sync::Arc;

use kube::Error;
use kube::Resource;
use kube::core::Status;
use kube::runtime::reflector::store::Writer;

use crate::api::{Exposure, ExposureSpec, Publication, ServiceRef, SpecHostname};
use crate::config::Config;
use crate::controller::context::Context;
use crate::controller::events;
use crate::controller::reconcile::{error_policy, is_gone, reconcile};
use crate::providers::route;

fn refused(code: u16) -> Error {
    Error::Api(Box::new(Status {
        code,
        message: "refused".to_owned(),
        ..Default::default()
    }))
}

#[test]
fn only_a_missing_object_means_the_object_is_gone() {
    assert!(is_gone(&refused(404)));
    // Anything else is a failure that the next pass may mend: a refusal, a
    // conflict, or a server that is down.
    for code in [401, 403, 409, 422, 500, 503] {
        assert!(!is_gone(&refused(code)), "{code}");
    }
}

fn config() -> Config {
    serde_saphyr::from_str(
        "clusterId: home-1\ninternalVip: 192.0.2.10\nroutes: { entryPoints: { internal: private, external: public } }\n",
    )
    .expect("the configuration parses")
}

fn context(client: kube::Client) -> Arc<Context> {
    let resource = route::kube::api_resource();
    let tcp_resource = route::kube::tcp_api_resource();
    Arc::new(Context::new(
        config(),
        client,
        resource.clone(),
        tcp_resource.clone(),
        Writer::<Exposure>::new(()).as_reader(),
        Writer::<kube::core::DynamicObject>::new(resource).as_reader(),
        Writer::<kube::core::DynamicObject>::new(tcp_resource).as_reader(),
        Writer::<k8s_openapi::api::core::v1::Service>::new(()).as_reader(),
        None,
        Vec::new(),
        events::Emitter::off(),
    ))
}

fn exposure() -> Arc<Exposure> {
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
    exposure.meta_mut().generation = Some(1);
    Arc::new(exposure)
}

/// The context of a pass against an address nothing listens on.
fn unreachable() -> kube::Client {
    kube::Client::try_from(kube::Config::new(
        "http://127.0.0.1:9".parse().expect("an address"),
    ))
    .expect("a client")
}

#[tokio::test]
async fn a_failed_reconciliation_is_counted_once_and_the_first_retry_waits_the_base() {
    let ctx = context(unreachable());
    let exposure = exposure();

    // The pass fails on its first write; the policy says what kube is to do
    // with the same failure `reconcile` counted.
    let error = reconcile(Arc::clone(&exposure), Arc::clone(&ctx))
        .await
        .expect_err("the API server is not there");
    assert!(!is_gone(&error));
    let action = error_policy(Arc::clone(&exposure), &error, Arc::clone(&ctx));
    assert_eq!(
        ctx.failures("git/git"),
        1,
        "one failure, however many hooks see it"
    );
    // 5 s, doubling per failure: the first retry is the base, not the second
    // doubling.
    assert!(
        format!("{action:?}").contains("5s"),
        "the first retry waits the base: {action:?}"
    );
}

#[test]
fn the_retry_backoff_doubles_up_to_the_cap_and_never_overflows() {
    use crate::controller::reconcile::delay;
    use std::time::Duration;

    assert_eq!(delay(0), Duration::ZERO);
    assert_eq!(delay(1), Duration::from_secs(5));
    assert_eq!(delay(2), Duration::from_secs(10));
    assert_eq!(
        delay(10),
        Duration::from_secs(300),
        "capped, not doubled past it"
    );
    // A streak of 31 and of any length: the shift stays in the type, and the
    // cap holds. A count this large is not imagined: the counter saturates.
    assert_eq!(delay(31), Duration::from_secs(300));
    assert_eq!(delay(u32::MAX), Duration::from_secs(300));
}
