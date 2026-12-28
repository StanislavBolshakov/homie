//! The active check against servers of this process: a DNS server, TLS
//! servers with certificates of a private CA, and servers that fail the way
//! the real ones do.

mod common;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::certs::server_config_with;
use common::fixture;
use common::{
    DnsAnswer, HOSTNAME, OTHER_HOSTNAME, VIP, closed_port, dns_server, dns_server_that_stalls,
    plain_http_server, response, server_config, tcp_server_that_stalls, tls_server,
    tls_server_that_stalls, traefik_not_found,
};
use homie::config::{ReadinessConfig, Schedule, Timeouts};
use homie::model::Hostname;
use homie::readiness::dns::DnsFailure;
use homie::readiness::http::HttpFailure;
use homie::readiness::http::MAX_BODY_BYTES;
use homie::readiness::tcp::TcpFailure;
use homie::readiness::tls::TlsFailure;
use homie::readiness::{Failure, ProbeOutcome, Prober, Report, Stage};
use homie::renderer::UnroutedAnswer;
use homie::renderer::traefik;

fn hostname() -> Hostname {
    Hostname::parse(HOSTNAME).unwrap()
}

fn trusted() -> Vec<PathBuf> {
    vec![fixture().ca.clone()]
}

/// A configuration with short bounds: every stage gives up after a second.
fn config(resolver: SocketAddr, port: u16, ca_files: Vec<PathBuf>) -> ReadinessConfig {
    ReadinessConfig {
        resolver,
        port,
        ca_files,
        insecure_tls: false,
        timeouts: Timeouts {
            dns: 1,
            tcp: 1,
            tls: 1,
            http: 1,
            endpoints: 5,
        },
        schedule: Schedule::default(),
    }
}

/// A prober that knows the answer of Traefik without a route.
fn prober(resolver: SocketAddr, port: u16, ca_files: Vec<PathBuf>) -> Prober {
    Prober::new(&config(resolver, port, ca_files), traefik::UNROUTED)
        .expect("the trust store loads")
}

/// The failure of a report that is not ready.
fn failure(report: &Report) -> Failure {
    report.result.clone().expect_err("the check must fail")
}

/// The name resolves to the VIP, and a TLS server with the certificate of
/// the fixture answers `responder` on a port of its own.
async fn against(responder: Vec<u8>) -> Prober {
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let port = tls_server(server_config(&fixture().cert), responder)
        .await
        .port();
    prober(dns, port, trusted())
}

#[tokio::test]
async fn a_route_that_answers_is_served() {
    let report = against(response(
        "200 OK",
        &["Content-Type: text/html"],
        "<h1>Welcome</h1>",
    ))
    .await
    .check(&hostname(), VIP)
    .await;
    assert_eq!(report.result, Ok(ProbeOutcome::Served { status: 200 }));
    assert!(report.ready());
    assert!(report.certificate_verified);
    assert_eq!(report.reason(), "Served");
}

#[tokio::test]
async fn a_redirect_and_a_login_are_served_too() {
    // One resolver for both checks: the answer of the DNS stage is the same,
    // only the answer of the entry point differs.
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let port = tls_server(
        server_config(&fixture().cert),
        response("302 Found", &["Location: /user/login"], ""),
    )
    .await
    .port();
    let report = prober(dns, port, trusted()).check(&hostname(), VIP).await;
    assert_eq!(report.result, Ok(ProbeOutcome::Served { status: 302 }));
    assert!(report.ready());

    let port = tls_server(
        server_config(&fixture().cert),
        response(
            "401 Unauthorized",
            &["WWW-Authenticate: Basic realm=\"x\""],
            "",
        ),
    )
    .await
    .port();
    let report = prober(dns, port, trusted()).check(&hostname(), VIP).await;
    assert_eq!(report.result, Ok(ProbeOutcome::Served { status: 401 }));
    assert!(report.ready());
}

#[tokio::test]
async fn the_404_of_traefik_proves_no_route() {
    // The entry point answers, with a certificate everyone trusts.
    let report = against(traefik_not_found())
        .await
        .check(&hostname(), VIP)
        .await;
    assert_eq!(report.result, Ok(ProbeOutcome::Unrouted));
    assert!(!report.ready());
    assert_eq!(report.reason(), "Unrouted");
    assert!(
        report.message().contains("no route matched"),
        "{}",
        report.message()
    );
}

/// An entry point that accepts the post-quantum group alone, as an ingress
/// can be told to, is served: the check offers that group first.
#[tokio::test]
async fn a_server_that_accepts_the_post_quantum_group_alone_is_served() {
    let mut provider = rustls::crypto::aws_lc_rs::default_provider();
    provider.kx_groups = vec![rustls::crypto::aws_lc_rs::kx_group::X25519MLKEM768];
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let port = tls_server(
        server_config_with(&fixture().cert, Arc::new(provider)),
        traefik_not_found(),
    )
    .await
    .port();
    let report = prober(dns, port, trusted()).check(&hostname(), VIP).await;
    assert_eq!(report.result, Ok(ProbeOutcome::Unrouted));
    assert!(report.certificate_verified);
}

#[tokio::test]
async fn a_404_of_the_service_is_a_route() {
    let report = against(response(
        "404 Not Found",
        &["Content-Type: text/html"],
        "<h1>Not Found</h1>",
    ))
    .await
    .check(&hostname(), VIP)
    .await;
    assert_eq!(report.result, Ok(ProbeOutcome::Served { status: 404 }));
    assert!(report.ready());
}

#[tokio::test]
async fn the_answer_without_a_route_is_the_one_the_renderer_names() {
    // The same server, the same 404. Told that the ingress answers without a
    // route in another way, the check sees an answer like any other.
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let port = tls_server(server_config(&fixture().cert), traefik_not_found())
        .await
        .port();
    let other_ingress = UnroutedAnswer {
        status: 418,
        body: "no such route",
    };
    let probe =
        Prober::new(&config(dns, port, trusted()), other_ingress).expect("the trust store loads");
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(report.result, Ok(ProbeOutcome::Served { status: 404 }));
}

#[tokio::test]
async fn insecure_tls_accepts_what_verification_refuses() {
    // The opt-in: a certificate of a CA nobody trusts and one for another
    // name pass, and the report says that nothing was verified.
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    for cert in [&fixture().untrusted_cert, &fixture().other_cert] {
        let port = tls_server(server_config(cert), response("200 OK", &[], "ok"))
            .await
            .port();
        let mut insecure = config(dns, port, vec![]);
        insecure.insecure_tls = true;
        let probe = Prober::new(&insecure, traefik::UNROUTED).expect("no trust store to load");
        let report = probe.check(&hostname(), VIP).await;
        assert_eq!(
            report.result,
            Ok(ProbeOutcome::Served { status: 200 }),
            "{report:?}"
        );
        assert!(report.ready());
        assert!(!report.certificate_verified);
        assert!(
            report
                .message()
                .contains("not verified: readiness.insecureTLS"),
            "{}",
            report.message()
        );
    }
}

#[tokio::test]
async fn insecure_tls_still_needs_tls() {
    // The opt-in looks at no certificate. A port without TLS is not a certificate.
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let port = plain_http_server(response("200 OK", &[], "ok"))
        .await
        .port();
    let mut insecure = config(dns, port, vec![]);
    insecure.insecure_tls = true;
    let probe = Prober::new(&insecure, traefik::UNROUTED).expect("no trust store to load");
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(failure(&report).stage(), Stage::Tls);
    assert!(!report.ready());
}

#[tokio::test]
async fn a_5xx_is_not_ready() {
    let report = against(response("502 Bad Gateway", &[], "Bad Gateway\n"))
        .await
        .check(&hostname(), VIP)
        .await;
    assert_eq!(report.result, Ok(ProbeOutcome::UnexpectedStatus(502)));
    assert!(!report.ready());
    assert_eq!(report.reason(), "HttpStatus");
}

#[tokio::test]
async fn a_large_answer_is_cut_not_read_whole() {
    // A page far larger than the bound is served all the same.
    let report = against(response("200 OK", &[], &"x".repeat(100_000)))
        .await
        .check(&hostname(), VIP)
        .await;
    assert_eq!(report.result, Ok(ProbeOutcome::Served { status: 200 }));
    assert!(report.ready());

    // What the stage judges on is the first `MAX_BODY_BYTES` of the body:
    // an answer that carries the answer without a route in those bytes, and
    // more after them, is refused as unrouted. Read whole, the same answer
    // would be an answer of a service like any other.
    let unrouted_body: &'static str = Box::leak("u".repeat(MAX_BODY_BYTES).into_boxed_str());
    let unrouted = UnroutedAnswer {
        status: 404,
        body: unrouted_body,
    };
    let answer = format!("{unrouted_body}{}", "x".repeat(100_000));
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let port = tls_server(
        server_config(&fixture().cert),
        response("404 Not Found", &[], &answer),
    )
    .await
    .port();
    let probe =
        Prober::new(&config(dns, port, trusted()), unrouted).expect("the trust store loads");
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(report.result, Ok(ProbeOutcome::Unrouted));
    assert!(!report.ready());
}

#[tokio::test]
async fn a_certificate_of_a_ca_nobody_trusts_is_refused() {
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let port = tls_server(
        server_config(&fixture().untrusted_cert),
        response("200 OK", &[], "ok"),
    )
    .await
    .port();
    let report = prober(dns, port, trusted()).check(&hostname(), VIP).await;
    assert_eq!(failure(&report), Failure::Tls(TlsFailure::Untrusted));
    assert_eq!(report.reason(), "TlsUntrusted");
    assert!(!report.ready());
}

#[tokio::test]
async fn a_trusted_certificate_for_another_name_is_refused() {
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let port = tls_server(
        server_config(&fixture().other_cert),
        response("200 OK", &[], "ok"),
    )
    .await
    .port();
    let probe = prober(dns, port, trusted());
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(failure(&report), Failure::Tls(TlsFailure::HostnameMismatch));
    assert_eq!(report.reason(), "TlsHostnameMismatch");
    // The certificate fits the other name: asked for that one, the same server passes.
    let other = Hostname::parse(OTHER_HOSTNAME).unwrap();
    assert!(probe.check(&other, VIP).await.ready());
}

#[tokio::test]
async fn the_hostname_does_not_resolve() {
    let probe = prober(dns_server(DnsAnswer::NotFound).await, 443, vec![]);
    let report = probe.check(&hostname(), VIP).await;
    // The name exists nowhere: NXDOMAIN.
    assert_eq!(failure(&report), Failure::Dns(DnsFailure::NotFound));
    assert_eq!(report.reason(), "DnsNotResolved");
    assert_eq!(failure(&report).stage(), Stage::Dns);

    // The name exists and has no address.
    let probe = prober(dns_server(DnsAnswer::NoData).await, 443, vec![]);
    assert_eq!(
        probe.check(&hostname(), VIP).await.reason(),
        "DnsNotResolved"
    );
}

#[tokio::test]
async fn the_hostname_resolves_somewhere_else() {
    // A record that points away from the VIP is a DNS problem, not a route problem.
    let elsewhere = Ipv4Addr::new(127, 0, 0, 2);
    let probe = prober(dns_server(DnsAnswer::Address(elsewhere)).await, 443, vec![]);
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(
        failure(&report),
        Failure::Dns(DnsFailure::Mismatch {
            resolved: vec![elsewhere]
        })
    );
    assert_eq!(report.reason(), "DnsMismatch");
}

#[tokio::test]
async fn a_dns_server_that_does_not_answer_is_a_timeout() {
    let probe = prober(dns_server_that_stalls().await, 443, vec![]);
    let start = Instant::now();
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(
        failure(&report),
        Failure::Dns(DnsFailure::Unavailable("timeout".to_owned()))
    );
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "bounded: {:?}",
        start.elapsed()
    );
}

#[tokio::test]
async fn a_dns_server_that_is_down_is_unavailable() {
    let down = SocketAddr::from((VIP, closed_port().await));
    let report = prober(down, 443, vec![]).check(&hostname(), VIP).await;
    assert_eq!(report.reason(), "DnsUnavailable");
    assert_eq!(report.message(), failure(&report).to_string());
    assert!(report.message().contains("refused"), "{}", report.message());
}

#[tokio::test]
async fn a_closed_port_is_refused_at_the_tcp_stage() {
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let report = prober(dns, closed_port().await, vec![])
        .check(&hostname(), VIP)
        .await;
    assert_eq!(failure(&report), Failure::Tcp(TcpFailure::Refused));
    assert_eq!(report.reason(), "TcpRefused");
}

#[tokio::test]
async fn an_address_that_drops_packets_times_out_at_the_tcp_stage() {
    // A record in order, an entry point that is not reachable from here.
    let unreachable = Ipv4Addr::new(10, 255, 255, 1);
    let dns = dns_server(DnsAnswer::Address(unreachable)).await;
    let report = prober(dns, 443, vec![])
        .check(&hostname(), unreachable)
        .await;
    assert_eq!(failure(&report), Failure::Tcp(TcpFailure::Timeout));
    assert_eq!(report.reason(), "TcpTimeout");
}

#[tokio::test]
async fn a_stalled_handshake_is_a_tls_timeout() {
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let port = tcp_server_that_stalls().await.port();
    let start = Instant::now();
    let report = prober(dns, port, trusted()).check(&hostname(), VIP).await;
    assert_eq!(failure(&report), Failure::Tls(TlsFailure::Timeout));
    assert_eq!(report.reason(), "TlsTimeout");
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "bounded: {:?}",
        start.elapsed()
    );
}

#[tokio::test]
async fn plain_http_where_tls_is_expected_is_a_failed_handshake() {
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let port = plain_http_server(traefik_not_found()).await.port();
    let report = prober(dns, port, trusted()).check(&hostname(), VIP).await;
    assert_eq!(failure(&report).stage(), Stage::Tls);
    assert_eq!(report.reason(), "TlsHandshakeFailed");
}

#[tokio::test]
async fn a_server_that_never_answers_is_an_http_timeout() {
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let port = tls_server_that_stalls(server_config(&fixture().cert))
        .await
        .port();
    let start = Instant::now();
    let report = prober(dns, port, trusted()).check(&hostname(), VIP).await;
    assert_eq!(failure(&report), Failure::Http(HttpFailure::Timeout));
    assert_eq!(report.reason(), "HttpTimeout");
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "bounded: {:?}",
        start.elapsed()
    );
}
