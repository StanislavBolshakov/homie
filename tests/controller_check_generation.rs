//! The count of the failed checks of a route starts again with a new
//! generation of its Exposure: the backoff of the spec before is not
//! inherited. The servers are those of this process.

mod common;

use std::net::SocketAddr;
use std::time::Duration;

use common::fake_api::FakeApi;
use common::fixture;
use common::pass::{
    HOST, condition, config, context, exposure, held, pass, service, status, stored,
};
use common::{DnsAnswer, dns_server, server_config, tls_server, traefik_not_found};
use kube::Resource;

/// The `readiness` section, with a schedule of one second.
fn readiness(resolver: SocketAddr, port: u16) -> String {
    format!(
        "readiness:\n  resolver: '{resolver}'\n  port: {port}\n  caFiles: ['{}']\n  insecureTLS: false\n  timeouts: {{ dns: 2, tcp: 2, tls: 2, http: 2 }}\n  schedule: {{ minInterval: 1, backoff: 1, maxBackoff: 60 }}\n",
        fixture().ca.display()
    )
}

/// Whether `left` is `seconds`, give or take what the test took to run.
fn about(left: Option<Duration>, seconds: u64) -> bool {
    let right = Duration::from_secs(seconds);
    left.is_some_and(|left| left <= right && right - left < Duration::from_secs(1))
}

#[tokio::test]
async fn a_new_generation_starts_the_count_of_failed_checks_again() {
    let api = FakeApi::start().await;
    let resolver = dns_server(DnsAnswer::NotFound).await;
    let entry = tls_server(server_config(&fixture().cert), traefik_not_found()).await;
    let exposure = exposure(&[HOST], &[]);
    stored(&api, &exposure);
    let ctx = context(
        config(Some(&readiness(resolver, entry.port()))),
        &api,
        Some(service()),
    )
    .await;

    // The first failure waits the backoff.
    let again = pass(&ctx, &exposure).await;
    assert!(about(again.after, 1), "{:?}", again.after);
    assert_eq!(
        condition(&status(&api), "InternalRouteReady").reason,
        "DnsNotResolved"
    );

    // The second waits twice as long.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let again = pass(&ctx, &held(&api)).await;
    assert!(
        about(again.after, 2),
        "the second failure waits twice the backoff: {:?}",
        again.after
    );

    // The spec changed: the next failure is the first of the new generation,
    // and it waits the backoff again.
    tokio::time::sleep(Duration::from_millis(2100)).await;
    let mut changed = held(&api);
    changed.meta_mut().generation = Some(2);
    stored(&api, &changed);
    let again = pass(&ctx, &changed).await;
    assert!(
        about(again.after, 1),
        "the count started again with the new generation: {:?}",
        again.after
    );
    assert_eq!(
        condition(&status(&api), "InternalRouteReady").reason,
        "DnsNotResolved"
    );
}
