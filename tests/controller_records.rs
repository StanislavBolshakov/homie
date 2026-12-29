//! The DNS step of the controller and the check that follows it: what the
//! conditions say of a provider that is off and of none at all, and that a
//! route is checked only after its records are written.

mod common;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::fixture;
use common::mikrotik::Lab as RouterLab;
use common::pass::{self, HOST, condition, exposure, held, stored};
use common::records::{Rig, internal, shape};
use common::{DnsAnswer, dns_server_that, response, server_config, tls_server};
use homie::api::ExposureStatus;
use homie::api::SpecHostname;
use homie::api::conditions::reason;
use homie::config::CoreDnsConfig;
use homie::providers::Dns;
use homie::providers::coredns::CoreDns;
use kube::Resource;

const NO_DNS_PROVIDER: &str =
    "no DNS provider is configured for the internal names: nothing is written";

#[tokio::test]
async fn internal_names_with_no_dns_provider_at_all_are_an_error() {
    let rig = Rig::start(false, false, None).await;
    pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;
    assert!(
        rig.router.requests().is_empty(),
        "no credential left, nothing was asked"
    );
    let status = rig.status();
    assert_eq!(
        shape(condition(&status, "CoreDNSReady")),
        (
            "False".to_owned(),
            reason::NOT_CONFIGURED.to_owned(),
            NO_DNS_PROVIDER.to_owned()
        )
    );
    assert_eq!(rig.router_condition().1, reason::NOT_CONFIGURED);
    assert!(status.published.is_empty());
    // The names are asked for and delivered nowhere: not ready, degraded.
    let ready = condition(&status, "Ready");
    assert_eq!(
        (ready.status.as_str(), ready.reason.as_str()),
        ("False", reason::NOT_CONFIGURED)
    );
    let degraded = condition(&status, "Degraded");
    assert_eq!(
        (degraded.status.as_str(), degraded.reason.as_str()),
        ("True", reason::NOT_CONFIGURED)
    );
}

#[tokio::test]
async fn a_publication_turned_off_says_disabled_for_a_provider_that_is_off_too() {
    let rig = Rig::start(false, false, None).await;
    // A pass before, with a provider, published the name; the provider is
    // gone from the configuration and the publication is turned off.
    let mut exposure = held(&rig.api);
    exposure.status = Some(ExposureStatus {
        published: vec![internal(HOST)],
        ..ExposureStatus::default()
    });
    stored(&rig.api, &exposure);
    pass::pass(&rig.ctx, &exposure).await;
    assert_eq!(rig.router_condition().1, reason::NOT_CONFIGURED);

    let mut off = held(&rig.api);
    off.spec.internal.enabled = false;
    off.spec.internal.hostnames.clear();
    off.meta_mut().generation = Some(2);
    stored(&rig.api, &off);
    pass::pass(&rig.ctx, &off).await;

    let status = rig.status();
    for kind in ["InternalRouteReady", "CoreDNSReady", "MikroTikReady"] {
        assert_eq!(condition(&status, kind).reason, reason::DISABLED, "{kind}");
    }
}

/// CoreDNS on, for a zone the Exposure does not publish in, and nowhere to
/// be asked: the first request to it would fail the pass. Every call gets a
/// key file of its own: the tests of a binary run at the same time, and a
/// file written again while another test reads it is empty for a moment.
async fn coredns_of_another_zone() -> Dns {
    let key = fixture().dir().join(format!(
        "tsig-of-a-server-that-is-not-there-{:?}.key",
        std::thread::current().id()
    ));
    std::fs::write(&key, "a2V5LW9mLWEtc2VydmVyLXRoYXQtaXMtbm90LXRoZXJlCg==").unwrap();
    let config: CoreDnsConfig = serde_saphyr::from_str(&format!(
        "server: '127.0.0.1:{}'\nzones: [home.example.com]\ntsig: {{ keyName: homie-key.example.com, secretFile: '{}' }}\ntimeoutSeconds: 2\n",
        common::closed_port().await,
        key.display(),
    ))
    .unwrap();
    Dns::CoreDns(Arc::new(
        CoreDns::new(&config, 300).expect("the provider starts"),
    ))
}

#[tokio::test]
async fn a_name_under_no_zone_of_coredns_is_not_its_failure_while_another_provider_delivers_it() {
    let router = RouterLab::shared().router().await;
    let mikrotik = Dns::MikroTik(Arc::new(RouterLab::shared().provider(&router, 5)));
    let rig = Rig::with_dns(vec![coredns_of_another_zone().await, mikrotik], false, None).await;

    pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;

    let status = rig.status();
    assert_eq!(rig.router_condition().0, "True", "the router delivers");
    assert_eq!(
        shape(condition(&status, "CoreDNSReady")),
        (
            "False".to_owned(),
            "NotApplicable".to_owned(),
            "no hostname is under a zone of this provider: nothing is written".to_owned()
        )
    );
    let ready = shape(condition(&status, "Ready"));
    assert_eq!(
        (ready.0.as_str(), ready.1.as_str()),
        ("True", reason::ALL_READY)
    );
    let degraded = shape(condition(&status, "Degraded"));
    assert_eq!(
        (degraded.0.as_str(), degraded.1.as_str()),
        ("False", reason::NOT_DEGRADED)
    );
    assert_eq!(status.published, vec![internal(HOST)]);
}

#[tokio::test]
async fn a_name_that_no_provider_that_is_on_has_a_zone_for_is_not_ready() {
    let rig = Rig::with_dns(vec![coredns_of_another_zone().await], false, None).await;

    pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;

    let nobody =
        "git.example.com is under no zone of any DNS provider that is on: nothing is written";
    let status = rig.status();
    assert_eq!(
        shape(condition(&status, "CoreDNSReady")),
        (
            "False".to_owned(),
            reason::ZONE_NOT_MANAGED.to_owned(),
            nobody.to_owned()
        )
    );
    assert_eq!(rig.router_condition().1, reason::PROVIDER_OFF);
    assert_eq!(
        shape(condition(&status, "Ready")),
        (
            "False".to_owned(),
            reason::ZONE_NOT_MANAGED.to_owned(),
            nobody.to_owned()
        )
    );
    let degraded = shape(condition(&status, "Degraded"));
    assert_eq!(
        (degraded.0.as_str(), degraded.1.as_str()),
        ("True", reason::ZONE_NOT_MANAGED)
    );
    assert!(status.published.is_empty());
}

/// The `readiness` section for a resolver and an entry point: the CA of the
/// fixture, and short bounds.
fn readiness(resolver: SocketAddr, port: u16, ca: &Path) -> String {
    format!(
        "readiness:\n  resolver: '{resolver}'\n  port: {port}\n  caFiles: ['{}']\n  insecureTLS: false\n  timeouts: {{ dns: 2, tcp: 2, tls: 2, http: 2 }}\n",
        ca.display()
    )
}

fn about(left: Option<Duration>, seconds: u64) -> bool {
    let right = Duration::from_secs(seconds);
    left.is_some_and(|left| left <= right && right - left < Duration::from_secs(1))
}

#[tokio::test]
async fn a_new_route_is_checked_after_its_records_and_is_ready_on_its_first_pass() {
    let entry = tls_server(
        server_config(&fixture().cert),
        response("200 OK", &["Content-Type: text/plain"], "Forgejo\n"),
    )
    .await;
    // The resolver answers as the one of the clients would: the name exists
    // once a provider wrote it.
    let router = RouterLab::shared().router().await;
    let written = router.clone();
    let asks = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asks);
    let resolver = dns_server_that(move || {
        let records = written.records(HOST);
        seen.lock().unwrap().push(records.len());
        if records.is_empty() {
            DnsAnswer::NotFound
        } else {
            DnsAnswer::Address(common::VIP)
        }
    })
    .await;
    let rig = Rig::with_router(
        router,
        true,
        false,
        Some(&readiness(resolver, entry.port(), &fixture().ca)),
    )
    .await;

    let again = pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;

    assert_eq!(rig.router.records(HOST).len(), 1, "the record is written");
    assert_eq!(
        *asks.lock().unwrap(),
        [1],
        "the name was asked for once, and after the record was there"
    );
    let status = rig.status();
    let route = condition(&status, "InternalRouteReady");
    assert_eq!(
        (route.status.as_str(), route.reason.as_str()),
        ("True", reason::SERVED)
    );
    let ready = condition(&status, "Ready");
    assert_eq!(
        (ready.status.as_str(), ready.reason.as_str()),
        ("True", reason::ALL_READY)
    );
    assert_eq!(condition(&status, "Degraded").status, "False");
    assert!(about(again.after, 300), "{:?}", again.after);
}

#[tokio::test]
async fn when_the_records_fail_the_check_says_what_the_clients_see() {
    let entry = tls_server(
        server_config(&fixture().cert),
        response("200 OK", &["Content-Type: text/plain"], "Forgejo\n"),
    )
    .await;
    let router = RouterLab::shared().router().await;
    router.fail(
        1,
        "500 Internal Server Error",
        r#"{"detail":"no memory","error":500,"message":"Internal Server Error"}"#,
    );
    let written = router.clone();
    let resolver = dns_server_that(move || {
        if written.records(HOST).is_empty() {
            DnsAnswer::NotFound
        } else {
            DnsAnswer::Address(common::VIP)
        }
    })
    .await;
    let rig = Rig::with_router(
        router,
        true,
        false,
        Some(&readiness(resolver, entry.port(), &fixture().ca)),
    )
    .await;

    let again = pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;

    assert!(again.retry, "the provider is asked again");
    let status = rig.status();
    assert_eq!(condition(&status, "MikroTikReady").status, "False");
    let route = condition(&status, "InternalRouteReady");
    assert_eq!(
        (route.status.as_str(), route.reason.as_str()),
        ("False", "DnsNotResolved")
    );
    assert_eq!(condition(&status, "Degraded").status, "True");
}

/// A schedule that would run the next check a second after a failure.
fn eager(resolver: SocketAddr, port: u16, ca: &Path) -> String {
    format!(
        "readiness:\n  resolver: '{resolver}'\n  port: {port}\n  caFiles: ['{}']\n  insecureTLS: false\n  timeouts: {{ dns: 2, tcp: 2, tls: 2, http: 2 }}\n  schedule: {{ interval: 300, minInterval: 1, backoff: 1, maxBackoff: 4 }}\n",
        ca.display()
    )
}

#[tokio::test]
async fn a_failing_pass_waits_its_backoff_even_when_the_check_is_due_sooner() {
    let entry = tls_server(
        server_config(&fixture().cert),
        response("200 OK", &["Content-Type: text/plain"], "Forgejo\n"),
    )
    .await;
    let router = RouterLab::shared().router().await;
    router.fail(
        1,
        "500 Internal Server Error",
        r#"{"detail":"no memory","error":500,"message":"Internal Server Error"}"#,
    );
    let written = router.clone();
    let resolver = dns_server_that(move || {
        if written.records(HOST).is_empty() {
            DnsAnswer::NotFound
        } else {
            DnsAnswer::Address(common::VIP)
        }
    })
    .await;
    let rig = Rig::with_router(
        router,
        true,
        false,
        Some(&eager(resolver, entry.port(), &fixture().ca)),
    )
    .await;

    let again = pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;

    // The records failed, and the check with them: the next check would be
    // due in 1 s, but the retry backoff of the pass is 5 s, and the pass is
    // not hurried past it. The check runs late; the records do not retry
    // before their own backoff is over.
    assert!(again.retry, "the records failed");
    assert_eq!(again.after, Some(Duration::from_secs(5)), "{again:?}");
}

/// What the drift counter says of one provider.
fn drift(handle: &metrics_exporter_prometheus::PrometheusHandle, provider: &str) -> Option<f64> {
    handle
        .render()
        .lines()
        .find(|line| {
            line.starts_with("homie_drift_detections_total")
                && line.contains(&format!("provider=\"{provider}\""))
        })
        .and_then(|line| line.rsplit(' ').next())
        .and_then(|value| value.parse().ok())
}

#[tokio::test]
async fn a_pass_the_clock_woke_counts_its_writes_as_drift() {
    let handle = homie::observability::metrics::install().expect("the recorder installs once");
    let rig = Rig::start(true, false, None).await;

    // The first pass is woken by the object, not by the clock: whatever it
    // writes, it is not drift.
    pass::pass(&rig.ctx, &exposure(&[HOST], &[])).await;
    assert_eq!(drift(&handle, "traefik"), None, "no drift for a change");
    assert_eq!(drift(&handle, "mikrotik"), None, "no drift for a change");

    // The clock asks for the Exposure again, and the pass finds a changed
    // spec: the route and the record are written again, and counted.
    let next = rig.changed(|next| {
        next.spec
            .internal
            .hostnames
            .push(SpecHostname::new("ci.example.com"));
    });
    rig.ctx.due_again("git/git", Some(Duration::ZERO));
    homie::controller::reconcile::reconcile(Arc::new(next.clone()), Arc::clone(&rig.ctx))
        .await
        .expect("the clock pass succeeds");

    assert_eq!(drift(&handle, "traefik"), Some(1.0));
    assert_eq!(drift(&handle, "mikrotik"), Some(1.0));
}
