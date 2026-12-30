//! The Service of a spec inside a pass: read from the API server when the
//! pass looks for it, missing, or without the port. None is cached.

mod common;

use common::fake_api::{FakeApi, Kind};
use common::pass::{
    HOST, condition, config, context, exposure, pass, requests, service, status, stored,
};
use homie::api::conditions::reason;

#[tokio::test]
async fn a_service_that_is_not_there_publishes_nothing() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = context(config(None), &api, None).await;

    pass(&ctx, &exposure).await;
    assert!(api.writes(Kind::Route).is_empty());
    let status = status(&api);
    assert_eq!(
        condition(&status, "InternalRouteReady").reason,
        reason::SERVICE_NOT_FOUND
    );
    assert_eq!(
        condition(&status, "CoreDNSReady").reason,
        reason::SERVICE_NOT_FOUND
    );
    assert!(
        requests(&api.sent())
            .iter()
            .any(|request| request.ends_with("/services/forgejo"))
    );
}

#[tokio::test]
async fn a_service_is_read_from_the_api_when_a_pass_looks_for_it() {
    let api = FakeApi::start().await;
    let service = service();
    api.put(
        Kind::Service,
        "git",
        "forgejo",
        serde_json::to_value(&service).expect("the Service is JSON"),
    );
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = context(config(None), &api, None).await;

    pass(&ctx, &exposure).await;
    assert_eq!(api.writes(Kind::Route).len(), 1);
    assert_eq!(status(&api).conditions[0].reason, reason::APPLIED);
}

#[tokio::test]
async fn a_port_the_service_does_not_have_publishes_nothing() {
    let api = FakeApi::start().await;
    let mut exposure = exposure(&[HOST], &[]);
    exposure.spec.service_ref.as_mut().unwrap().port = 8080;
    stored(&api, &exposure);
    let ctx = context(config(None), &api, Some(service())).await;

    pass(&ctx, &exposure).await;
    assert!(api.writes(Kind::Route).is_empty());
    assert_eq!(status(&api).conditions[0].reason, reason::PORT_NOT_FOUND);
}
