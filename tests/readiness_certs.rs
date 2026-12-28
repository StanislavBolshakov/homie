//! What the check trusts: the certificate is verified against the trusted
//! CAs, by the chain, the name and the validity, and the files of `caFiles`
//! are all or nothing. The servers are those of this process.

mod common;

use std::net::SocketAddr;
use std::path::PathBuf;

use common::fixture;
use common::{DnsAnswer, HOSTNAME, VIP, dns_server, response, server_config, tls_server};
use homie::config::{ReadinessConfig, Schedule, Timeouts};
use homie::model::Hostname;
use homie::readiness::tls::{TlsFailure, TrustStoreError, load_trust_store};
use homie::readiness::{Failure, ProbeOutcome, Prober};
use homie::renderer::traefik;
use rustls::pki_types::pem::PemObject;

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
fn failure(report: &homie::readiness::Report) -> Failure {
    report.result.clone().expect_err("the check must fail")
}

#[tokio::test]
async fn an_expired_certificate_is_refused_by_name() {
    // The validity is part of the verification: a certificate past its end is
    // named, not rejected as a defect in general.
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let port = tls_server(
        server_config(&fixture().expired_cert),
        response("200 OK", &[], "ok"),
    )
    .await
    .port();
    let report = prober(dns, port, trusted()).check(&hostname(), VIP).await;
    assert_eq!(failure(&report), Failure::Tls(TlsFailure::Expired));
    assert_eq!(report.reason(), "TlsExpired");
    assert!(!report.ready());
}

#[tokio::test]
async fn insecure_tls_looks_at_no_validity() {
    // With the opt-in the validity is not looked at: the certificate the
    // default check calls expired is accepted, and the report says the
    // certificate was not verified.
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let port = tls_server(
        server_config(&fixture().expired_cert),
        response("200 OK", &[], "ok"),
    )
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
    assert!(!report.certificate_verified);
    assert!(
        report
            .message()
            .contains("not verified: readiness.insecureTLS"),
        "{}",
        report.message()
    );
}

#[tokio::test]
async fn a_wildcard_certificate_serves_the_names_of_its_label() {
    // One name of the star matches: `*.example.com`
    // answers for `git.example.com`.
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let port = tls_server(
        server_config(&fixture().wildcard_cert),
        response("200 OK", &[], "ok"),
    )
    .await
    .port();
    let probe = prober(dns, port, trusted());
    assert!(
        probe.check(&hostname(), VIP).await.ready(),
        "the name of the star matches"
    );
    // The star of a certificate takes one label, not more: a name with two
    // over it is another name.
    let deeper = Hostname::parse("a.b.example.com").unwrap();
    let report = probe.check(&deeper, VIP).await;
    assert_eq!(failure(&report), Failure::Tls(TlsFailure::HostnameMismatch));
}

#[test]
fn the_trust_store_is_the_system_cas_and_the_files() {
    let system = load_trust_store(&[]).expect("the system store loads").len();
    assert!(system > 0, "the test host has a system CA store");
    assert_eq!(
        load_trust_store(&[fixture().ca.clone()]).unwrap().len(),
        system + 1
    );
}

#[test]
fn a_broken_ca_file_is_an_error_not_a_skipped_file() {
    let dir = fixture().dir();
    let missing = dir.join("missing.crt");
    let error = load_trust_store(std::slice::from_ref(&missing)).unwrap_err();
    let expected = TrustStoreError::Read {
        path: missing.display().to_string(),
        source: open_error(&missing),
    }
    .to_string();
    assert_eq!(error.to_string(), expected);

    for (name, content) in [
        ("not-pem.crt", "this is not a certificate\n"),
        ("empty.crt", ""),
    ] {
        let file = dir.join(name);
        std::fs::write(&file, content).unwrap();
        let error = load_trust_store(std::slice::from_ref(&file)).unwrap_err();
        assert_eq!(
            error.to_string(),
            TrustStoreError::NoCertificate(file.display().to_string()).to_string()
        );
    }
}

fn open_error(missing: &std::path::Path) -> rustls::pki_types::pem::Error {
    rustls::pki_types::CertificateDer::from_pem_file(missing).expect_err("the file does not exist")
}

#[test]
fn a_ca_file_with_several_certificates_loads_them_all() {
    // A PEM that holds more than one certificate is one file of CAs: both
    // are loaded, the file is not refused.
    let system = load_trust_store(&[]).expect("the system store loads").len();
    let both = fixture().dir().join("both-cas.pem");
    let mut text = std::fs::read_to_string(&fixture().ca).expect("the CA of the fixture");
    text.push_str(
        &std::fs::read_to_string(fixture().dir().join("stranger.pem")).expect("the other CA"),
    );
    std::fs::write(&both, text).expect("a file of two CAs");
    assert_eq!(load_trust_store(&[both]).unwrap().len(), system + 2);
}

#[test]
fn a_file_that_cannot_be_read_between_the_cas_is_an_error() {
    // One file of `caFiles` that cannot be read is an error, also next to
    // files that load.
    let missing = fixture().dir().join("missing.crt");
    let error = load_trust_store(&[fixture().ca.clone(), missing.clone()]).unwrap_err();
    assert!(matches!(error, TrustStoreError::Read { .. }), "{error}");
}

#[test]
fn a_directory_as_a_ca_file_is_an_error_not_a_store() {
    // A directory cannot be read as PEM: the load refuses it, it does not
    // skip it.
    let dir = fixture().dir().to_path_buf();
    let error = load_trust_store(std::slice::from_ref(&dir)).unwrap_err();
    assert!(matches!(error, TrustStoreError::Read { .. }), "{error}");
}

#[test]
fn a_file_that_loads_is_trusted_whatever_it_names() {
    // The errors of a `caFiles` file are these: it cannot be read, it is not
    // PEM, it holds no certificate. A certificate that is no CA is none of
    // them: the store takes it, and the checks decide what a chain that ends
    // there is worth.
    let system = load_trust_store(&[]).expect("the system store loads").len();
    let leaf = fixture().cert.0.clone();
    assert_eq!(load_trust_store(&[leaf]).unwrap().len(), system + 1);
}
