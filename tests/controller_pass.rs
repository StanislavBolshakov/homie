//! A pass of the controller against an API server that is not one: what is
//! sent, in which order, and what is not sent again.

mod common;

use std::time::Duration;

use common::fake_api::{FakeApi, Kind};
use common::pass::{
    HOST, condition, config, context, exposure, held, pass, requests, route, service, status,
    stored,
};
use homie::api::SpecHostname;
use homie::api::conditions::reason;
use homie::controller::Context;
use homie::controller::finalizer::FINALIZER;
use homie::renderer::{ANNOTATION_OWNER, LABEL_MANAGED_BY, LABEL_SCOPE};
use kube::Resource;
use serde_json::json;

const EXPOSURE: &str = "/apis/homie.twistedminds.ru/v1alpha1/namespaces/git/exposures/git";
const INTERNAL: &str = "/apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-internal";
const EXTERNAL: &str = "/apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-external";
const OTHER_FINALIZER: &str = "other.example.com/cleanup";

async fn ready_context(api: &FakeApi) -> std::sync::Arc<Context> {
    context(config(None), api, Some(service())).await
}

/// The first pass over an Exposure published inside: the finalizer, the
/// route, a look for an external route that is not there, the status.
const FIRST_PASS: [&str; 5] = [
    "PATCH /apis/homie.twistedminds.ru/v1alpha1/namespaces/git/exposures/git",
    "GET /apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-internal",
    "PATCH /apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-internal",
    "GET /apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-external",
    "PATCH /apis/homie.twistedminds.ru/v1alpha1/namespaces/git/exposures/git/status",
];

#[tokio::test]
async fn a_new_exposure_gets_its_finalizer_its_route_and_its_status() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = ready_context(&api).await;

    let again = pass(&ctx, &exposure).await;
    assert_eq!(again.after, Some(Duration::from_secs(600)));

    let sent = api.sent();
    assert_eq!(requests(&sent), FIRST_PASS.map(str::to_owned));
    assert_eq!(
        sent[0].body,
        json!({ "metadata": { "finalizers": [FINALIZER] } })
    );
    assert_eq!(sent[0].content_type, "application/merge-patch+json");
    // Server-side apply: the manager of HOMIE, and forced.
    assert_eq!(sent[2].content_type, "application/apply-patch+yaml");
    assert!(
        sent[2].query.contains("fieldManager=homie") && sent[2].query.contains("force=true"),
        "{}",
        sent[2].query
    );
    assert_eq!(sent[4].content_type, "application/merge-patch+json");
}

#[tokio::test]
async fn the_route_is_what_the_renderer_made_and_nothing_else() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST, "ci.example.com"], &[]);
    stored(&api, &exposure);
    let ctx = ready_context(&api).await;
    pass(&ctx, &exposure).await;

    let applied = &api.sent()[2].body;
    assert_eq!(applied["apiVersion"], "traefik.io/v1alpha1");
    assert_eq!(applied["kind"], "IngressRoute");
    assert_eq!(applied["metadata"]["name"], "git-internal");
    assert_eq!(applied["metadata"]["namespace"], "git");
    assert_eq!(applied["metadata"]["labels"][LABEL_MANAGED_BY], "homie");
    assert_eq!(applied["metadata"]["labels"][LABEL_SCOPE], "internal");
    assert_eq!(
        applied["metadata"]["annotations"][ANNOTATION_OWNER],
        "home-1/git/git/uid-1"
    );
    assert_eq!(
        applied["metadata"]["ownerReferences"][0],
        json!({
            "apiVersion": "homie.twistedminds.ru/v1alpha1",
            "kind": "Exposure",
            "name": "git",
            "uid": "uid-1",
            "controller": true,
            "blockOwnerDeletion": true,
        })
    );
    assert_eq!(
        applied["spec"],
        json!({
            "entryPoints": ["private"],
            "routes": [{
                "kind": "Rule",
                "match": "Host(`git.example.com`) || Host(`ci.example.com`)",
                "services": [{ "kind": "Service", "name": "forgejo", "port": 3000 }],
            }],
            "tls": { "certResolver": "internal-ca" },
        })
    );
    // Nothing read from the cluster is mixed into what is applied.
    assert!(applied["metadata"].get("resourceVersion").is_none());
    assert!(applied["metadata"].get("uid").is_none());
    assert!(applied.get("status").is_none());

    // The server adds what it adds: a uid, a version.
    let route = route(&api).expect("the route is held");
    assert_eq!(route["metadata"]["resourceVersion"], "2");
    assert_eq!(route["metadata"]["uid"], "git-internal-uid");
}

#[tokio::test]
async fn the_status_says_what_was_delivered_and_what_was_not() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = ready_context(&api).await;
    pass(&ctx, &exposure).await;

    let status = status(&api);
    assert_eq!(status.observed_generation, Some(1));
    assert_eq!(status.internal.as_deref(), Some("Enabled"));
    assert_eq!(status.external.as_deref(), Some("Disabled"));
    assert_eq!(status.conditions.len(), 7);
    let reason_code = |kind: &str| condition(&status, kind).reason.as_str();
    assert_eq!(condition(&status, "InternalRouteReady").status, "True");
    assert_eq!(reason_code("InternalRouteReady"), reason::APPLIED);
    assert_eq!(reason_code("ExternalRouteReady"), reason::DISABLED);
    assert_eq!(reason_code("CoreDNSReady"), reason::NOT_CONFIGURED);
    assert_eq!(reason_code("MikroTikReady"), reason::NOT_CONFIGURED);
    assert_eq!(reason_code("ExternalDNSReady"), reason::DISABLED);
    assert_eq!(condition(&status, "Ready").status, "False");
    assert_eq!(reason_code("Ready"), reason::NOT_CONFIGURED);
    assert_eq!(condition(&status, "Degraded").status, "True");

    // The status patch carries the status and nothing else.
    let patch = &api.sent()[4].body;
    assert_eq!(patch.as_object().map(|body| body.len()), Some(1));
    assert!(patch.get("status").is_some());
}

#[tokio::test]
async fn the_next_pass_sends_nothing_but_reads() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = ready_context(&api).await;
    pass(&ctx, &exposure).await;
    api.clear_sent();

    let again = pass(&ctx, &held(&api)).await;
    assert_eq!(again.after, Some(Duration::from_secs(600)));
    assert_eq!(
        requests(&api.sent()),
        [format!("GET {INTERNAL}"), format!("GET {EXTERNAL}")]
    );
}

#[tokio::test]
async fn a_changed_spec_updates_the_route_and_the_status() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = ready_context(&api).await;
    pass(&ctx, &exposure).await;
    let mut changed = held(&api);
    changed
        .spec
        .internal
        .hostnames
        .push(SpecHostname::new("ci.example.com"));
    changed.meta_mut().generation = Some(2);
    stored(&api, &changed);
    api.clear_sent();

    pass(&ctx, &changed).await;
    assert_eq!(
        requests(&api.sent()),
        [
            format!("GET {INTERNAL}"),
            format!("PATCH {INTERNAL}"),
            format!("GET {EXTERNAL}"),
            format!("PATCH {EXPOSURE}/status"),
        ]
    );
    let applied = &api.sent()[1].body;
    assert_eq!(
        applied["spec"]["routes"][0]["match"],
        "Host(`git.example.com`) || Host(`ci.example.com`)"
    );
    assert_eq!(status(&api).observed_generation, Some(2));
    assert_eq!(
        route(&api).expect("the route is held")["metadata"]["resourceVersion"],
        "4"
    );
}

#[tokio::test]
async fn a_route_of_someone_else_with_our_name_is_left_alone() {
    let api = FakeApi::start().await;
    let theirs = json!({
        "apiVersion": "traefik.io/v1alpha1",
        "kind": "IngressRoute",
        "metadata": { "name": "git-internal", "namespace": "git", "labels": { "team": "home" } },
        "spec": { "routes": [{ "match": "Host(`theirs.example.com`)" }] },
    });
    api.put(Kind::Route, "git", "git-internal", theirs.clone());
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = ready_context(&api).await;

    pass(&ctx, &exposure).await;
    assert!(api.writes(Kind::Route).is_empty());
    assert_eq!(route(&api), Some(theirs));
    let status = status(&api);
    assert_eq!(
        condition(&status, "InternalRouteReady").reason,
        reason::OBJECT_NAME_CONFLICT
    );
    assert_eq!(
        condition(&status, "Degraded").reason,
        reason::OBJECT_NAME_CONFLICT
    );
}

#[tokio::test]
async fn an_exposure_that_publishes_nothing_withdraws_what_it_had() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST], &[HOST]);
    stored(&api, &exposure);
    let ctx = ready_context(&api).await;
    pass(&ctx, &exposure).await;
    let mut off = held(&api);
    off.spec.internal.enabled = false;
    off.spec.external.enabled = false;
    off.meta_mut().generation = Some(2);
    stored(&api, &off);
    api.clear_sent();

    let again = pass(&ctx, &off).await;
    assert_eq!(again.after, Some(Duration::from_secs(600)));
    assert_eq!(
        requests(&api.sent()),
        [
            format!("GET {INTERNAL}"),
            format!("DELETE {INTERNAL}"),
            format!("GET {EXTERNAL}"),
            format!("PATCH {EXPOSURE}/status"),
        ]
    );
    assert!(route(&api).is_none());
    let status = status(&api);
    assert_eq!(status.internal.as_deref(), Some("Disabled"));
    assert_eq!(status.external.as_deref(), Some("Disabled"));
    assert_eq!(condition(&status, "Ready").status, "False");
    assert_eq!(condition(&status, "Ready").reason, reason::FAILED);
    assert_eq!(condition(&status, "Degraded").status, "False");
}

#[tokio::test]
async fn turning_the_publication_off_removes_the_route() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = ready_context(&api).await;
    pass(&ctx, &exposure).await;
    let mut off = held(&api);
    off.spec.internal.enabled = false;
    off.meta_mut().generation = Some(2);
    stored(&api, &off);
    api.clear_sent();

    pass(&ctx, &off).await;
    assert_eq!(
        requests(&api.sent()),
        [
            format!("GET {INTERNAL}"),
            format!("DELETE {INTERNAL}"),
            format!("GET {EXTERNAL}"),
            format!("PATCH {EXPOSURE}/status"),
        ]
    );
    assert!(route(&api).is_none());
    let status = status(&api);
    assert_eq!(status.internal.as_deref(), Some("Disabled"));
    assert_eq!(
        condition(&status, "InternalRouteReady").reason,
        reason::DISABLED
    );
}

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
async fn a_service_the_cache_has_not_yet_is_read_from_the_api() {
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
    let ctx = ready_context(&api).await;

    pass(&ctx, &exposure).await;
    assert!(api.writes(Kind::Route).is_empty());
    assert_eq!(status(&api).conditions[0].reason, reason::PORT_NOT_FOUND);
}

#[tokio::test]
async fn an_external_publication_waits_for_its_provider_and_publishes_no_route() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST], &["git.example.org"]);
    stored(&api, &exposure);
    let ctx = ready_context(&api).await;

    pass(&ctx, &exposure).await;
    let written = api
        .sent()
        .iter()
        .filter(|sent| sent.method != "GET" && sent.path.contains("git-external"))
        .count();
    assert_eq!(written, 0);
    let status = status(&api);
    assert_eq!(status.external.as_deref(), Some("Enabled"));
    assert_eq!(
        condition(&status, "ExternalRouteReady").reason,
        reason::EXTERNAL_UNAVAILABLE
    );
    assert_eq!(
        condition(&status, "ExternalDNSReady").reason,
        reason::NOT_CONFIGURED
    );
}

#[tokio::test]
async fn deletion_removes_the_routes_then_the_finalizer_and_only_that_one() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST], &[HOST]);
    stored(&api, &exposure);
    let ctx = ready_context(&api).await;
    pass(&ctx, &exposure).await;
    let mut deleting = held(&api);
    deleting.meta_mut().deletion_timestamp =
        Some(serde_json::from_value(json!("2026-01-01T00:00:01Z")).expect("a time"));
    deleting.meta_mut().finalizers = Some(vec![FINALIZER.to_owned(), OTHER_FINALIZER.to_owned()]);
    stored(&api, &deleting);
    api.clear_sent();

    let again = pass(&ctx, &deleting).await;
    assert_eq!(again.after, None);
    let sent = api.sent();
    assert_eq!(
        requests(&sent),
        [
            format!("GET {INTERNAL}"),
            format!("DELETE {INTERNAL}"),
            format!("GET {EXTERNAL}"),
            format!("PATCH {EXPOSURE}"),
        ]
    );
    assert_eq!(
        sent[3].body,
        json!({ "metadata": { "finalizers": [OTHER_FINALIZER] } })
    );
    assert!(route(&api).is_none());
}

#[tokio::test]
async fn a_status_that_cannot_be_written_fails_the_pass_and_keeps_the_finalizer() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = ready_context(&api).await;
    api.refuse_status(Some(500));

    let error = homie::controller::reconcile::reconcile(
        std::sync::Arc::new(exposure.clone()),
        std::sync::Arc::clone(&ctx),
    )
    .await
    .expect_err("the status could not be written");
    assert!(
        !homie::controller::reconcile::is_gone(&error),
        "a refused status is not a gone object"
    );
    assert_eq!(ctx.failures("git/git"), 1, "the failure is counted");
    // The route went out before the status failed, and the finalizer is on
    // the object still: the pass failed after it, not instead of it.
    assert!(route(&api).is_some());
    assert_eq!(
        held(&api).meta().finalizers,
        Some(vec![FINALIZER.to_owned()])
    );

    // The server is back: the next pass writes the status, and the count
    // starts over.
    api.refuse_status(None);
    homie::controller::reconcile::reconcile(
        std::sync::Arc::new(held(&api)),
        std::sync::Arc::clone(&ctx),
    )
    .await
    .expect("the status is written now");
    assert_eq!(
        ctx.failures("git/git"),
        0,
        "the success starts the count over"
    );
}

#[tokio::test]
async fn a_refused_route_is_shown_as_failed_and_not_retried_at_once() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = ready_context(&api).await;
    api.refuse_routes(Some(403));

    let again = pass(&ctx, &exposure).await;
    assert_eq!(again.after, Some(Duration::from_secs(600)));
    let status = status(&api);
    assert_eq!(
        condition(&status, "InternalRouteReady").reason,
        reason::FAILED
    );
    assert!(
        condition(&status, "InternalRouteReady")
            .message
            .contains("403"),
        "{}",
        condition(&status, "InternalRouteReady").message
    );
}

#[tokio::test]
async fn a_route_that_cannot_be_reached_now_is_retried_after_the_backoff() {
    let api = FakeApi::start().await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = ready_context(&api).await;
    api.refuse_routes(Some(500));

    let again = pass(&ctx, &exposure).await;
    assert_eq!(again.after, Some(Duration::from_secs(5)));
    assert_eq!(status(&api).conditions[0].reason, reason::FAILED);
}
