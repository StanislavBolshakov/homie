//! The active check inside a pass: what it writes into the status, and when
//! it makes the controller come back. The servers are those of this process.

mod common;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use common::fake_api::FakeApi;
use common::fixture;
use common::pass::{
    HOST, condition, config, context, exposure, held, pass, requests, service, status, stored,
};
use common::{
    DnsAnswer, VIP, dns_server, dns_server_that, response, server_config, tls_server,
    traefik_not_found,
};
use homie::api::conditions::reason;
use kube::Resource;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const ROUTE: &str = "/apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-internal";
const EXTERNAL: &str = "/apis/traefik.io/v1alpha1/namespaces/git/ingressroutes/git-external";
const SERVICE: &str = "/api/v1/namespaces/git/services/forgejo";

/// The `readiness` section: short bounds.
fn readiness(resolver: SocketAddr, port: u16, ca_files: &[PathBuf], insecure: bool) -> String {
    let cas = ca_files
        .iter()
        .map(|path| format!("'{}'", path.display()))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "readiness:\n  resolver: '{resolver}'\n  port: {port}\n  caFiles: [{cas}]\n  insecureTLS: {insecure}\n  timeouts: {{ dns: 2, tcp: 2, tls: 2, http: 2 }}\n"
    )
}

fn about(left: Option<Duration>, seconds: u64) -> bool {
    let right = Duration::from_secs(seconds);
    left.is_some_and(|left| left <= right && right - left < Duration::from_secs(1))
}

#[tokio::test]
async fn a_route_that_answers_is_served_and_checked_again_after_the_interval() {
    let api = FakeApi::start().await;
    let resolver = dns_server(DnsAnswer::Address(VIP)).await;
    let entry = tls_server(
        server_config(&fixture().cert),
        response("200 OK", &["Content-Type: text/plain"], "Forgejo\n"),
    )
    .await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = context(
        config(Some(&readiness(
            resolver,
            entry.port(),
            &[fixture().ca.clone()],
            false,
        ))),
        &api,
        Some(service()),
    )
    .await;

    let again = pass(&ctx, &exposure).await;
    assert!(about(again.after, 300), "{:?}", again.after);
    let status = status(&api);
    assert_eq!(condition(&status, "InternalRouteReady").status, "True");
    assert_eq!(
        condition(&status, "InternalRouteReady").reason,
        reason::SERVED
    );
    assert!(
        condition(&status, "InternalRouteReady")
            .message
            .contains("git.example.com: the route answers with status 200"),
        "{}",
        condition(&status, "InternalRouteReady").message
    );

    // Nothing is asked again before the interval: the last answer stands.
    api.clear_sent();
    let again = pass(&ctx, &held(&api)).await;
    assert_eq!(
        requests(&api.sent()),
        [
            format!("GET {SERVICE}"),
            format!("GET {ROUTE}"),
            format!("GET {EXTERNAL}")
        ]
    );
    assert!(about(again.after, 300), "{:?}", again.after);
}

#[tokio::test]
async fn a_recreated_exposure_is_checked_again_and_not_dressed_in_the_old_answer() {
    let api = FakeApi::start().await;
    let queries = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&queries);
    let resolver = dns_server_that(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        DnsAnswer::Address(VIP)
    })
    .await;
    let entry = tls_server(
        server_config(&fixture().cert),
        response("200 OK", &["Content-Type: text/plain"], "Forgejo\n"),
    )
    .await;
    let readiness = readiness(resolver, entry.port(), &[fixture().ca.clone()], false);
    let first = exposure(&[HOST], &[]);
    stored(&api, &first);
    let ctx = context(config(Some(&readiness)), &api, Some(service())).await;

    pass(&ctx, &first).await;
    let checked = queries.load(Ordering::SeqCst);
    assert!(checked >= 1, "the first pass checked the route");

    // The same name, another uid: an object of its own. Its schedule starts
    // empty, and the answer of the predecessor does not stand for it.
    let mut recreated = exposure(&[HOST], &[]);
    recreated.meta_mut().uid = Some("uid-2".to_owned());
    recreated.meta_mut().generation = Some(1);
    stored(&api, &recreated);

    pass(&ctx, &recreated).await;
    assert!(
        queries.load(Ordering::SeqCst) > checked,
        "the route of the new object was checked, not inherited"
    );
}

#[tokio::test]
async fn the_answer_of_an_unrouted_request_is_not_a_served_route() {
    let api = FakeApi::start().await;
    let resolver = dns_server(DnsAnswer::Address(VIP)).await;
    let entry = tls_server(server_config(&fixture().cert), traefik_not_found()).await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = context(
        config(Some(&readiness(
            resolver,
            entry.port(),
            &[fixture().ca.clone()],
            false,
        ))),
        &api,
        Some(service()),
    )
    .await;

    let again = pass(&ctx, &exposure).await;
    // Not ready: checked again after the backoff, but not before `minInterval`.
    assert!(about(again.after, 30), "{:?}", again.after);
    let status = status(&api);
    assert_eq!(condition(&status, "InternalRouteReady").status, "False");
    assert_eq!(condition(&status, "InternalRouteReady").reason, "Unrouted");
    assert_eq!(condition(&status, "Degraded").reason, "Unrouted");
}

#[tokio::test]
async fn a_hostname_that_does_not_resolve_stops_at_dns_and_is_retried_after_its_backoff() {
    let api = FakeApi::start().await;
    let resolver = dns_server(DnsAnswer::NotFound).await;
    let entry = tls_server(server_config(&fixture().cert), traefik_not_found()).await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = context(
        config(Some(&readiness(
            resolver,
            entry.port(),
            &[fixture().ca.clone()],
            false,
        ))),
        &api,
        Some(service()),
    )
    .await;

    let again = pass(&ctx, &exposure).await;
    assert!(about(again.after, 30), "{:?}", again.after);
    assert_eq!(status(&api).conditions[0].reason, "DnsNotResolved");

    // The route object is in place: the next pass reads it, and asks nothing.
    api.clear_sent();
    let again = pass(&ctx, &held(&api)).await;
    assert_eq!(
        requests(&api.sent()),
        [
            format!("GET {SERVICE}"),
            format!("GET {ROUTE}"),
            format!("GET {EXTERNAL}")
        ]
    );
    assert!(about(again.after, 30), "{:?}", again.after);
    assert_eq!(status(&api).conditions[0].reason, "DnsNotResolved");
}

#[tokio::test]
async fn a_certificate_nobody_trusts_is_refused_by_name() {
    let api = FakeApi::start().await;
    let resolver = dns_server(DnsAnswer::Address(VIP)).await;
    let entry = tls_server(
        server_config(&fixture().untrusted_cert),
        response("200 OK", &["Content-Type: text/plain"], "Forgejo\n"),
    )
    .await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = context(
        config(Some(&readiness(
            resolver,
            entry.port(),
            &[fixture().ca.clone()],
            false,
        ))),
        &api,
        Some(service()),
    )
    .await;

    pass(&ctx, &exposure).await;
    let status = status(&api);
    assert_eq!(
        condition(&status, "InternalRouteReady").reason,
        "TlsUntrusted"
    );
    assert_eq!(condition(&status, "Ready").status, "False");
}

#[tokio::test]
async fn with_insecure_tls_the_untrusted_certificate_is_accepted_and_the_status_says_so() {
    let api = FakeApi::start().await;
    let resolver = dns_server(DnsAnswer::Address(VIP)).await;
    let entry = tls_server(
        server_config(&fixture().untrusted_cert),
        response("200 OK", &["Content-Type: text/plain"], "Forgejo\n"),
    )
    .await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = context(
        config(Some(&readiness(resolver, entry.port(), &[], true))),
        &api,
        Some(service()),
    )
    .await;

    pass(&ctx, &exposure).await;
    let status = status(&api);
    assert_eq!(
        condition(&status, "InternalRouteReady").reason,
        reason::SERVED
    );
    assert!(
        condition(&status, "InternalRouteReady")
            .message
            .contains("the certificate was not verified: readiness.insecureTLS"),
        "{}",
        condition(&status, "InternalRouteReady").message
    );
}
