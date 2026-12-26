use std::io;

use rustls::CertificateError as Cert;

use crate::readiness::dns::DnsFailure;
use crate::readiness::http::HttpFailure;
use crate::readiness::tcp::TcpFailure;
use crate::readiness::tls::{TlsFailure, classify, client_config};
use crate::readiness::{Failure, Stage};

fn wrapped(error: rustls::Error) -> io::Error {
    // How `tokio-rustls` reports a handshake failure.
    io::Error::new(io::ErrorKind::InvalidInput, error)
}

#[test]
fn the_certificate_is_told_by_its_defect() {
    // What `rustls` reports when it validates a certificate: with and without
    // the time and the name it checked against.
    let now = rustls::pki_types::UnixTime::since_unix_epoch(std::time::Duration::from_secs(
        1_800_000_000,
    ));
    let name = || rustls::pki_types::ServerName::try_from("git.example.com".to_owned()).unwrap();
    let cases = [
        (Cert::Expired, TlsFailure::Expired),
        (
            Cert::ExpiredContext {
                not_after: now,
                time: now,
            },
            TlsFailure::Expired,
        ),
        (Cert::NotValidYet, TlsFailure::NotYetValid),
        (
            Cert::NotValidYetContext {
                not_before: now,
                time: now,
            },
            TlsFailure::NotYetValid,
        ),
        (Cert::UnknownIssuer, TlsFailure::Untrusted),
        (Cert::NotValidForName, TlsFailure::HostnameMismatch),
        (
            Cert::NotValidForNameContext {
                expected: name(),
                presented: vec!["other.example.com".to_owned()],
            },
            TlsFailure::HostnameMismatch,
        ),
    ];
    for (certificate, expected) in cases {
        assert_eq!(
            classify(&wrapped(rustls::Error::InvalidCertificate(certificate))),
            expected,
            "{expected}"
        );
    }
}

#[test]
fn another_certificate_defect_is_a_rejection() {
    let failure = classify(&wrapped(rustls::Error::InvalidCertificate(
        Cert::BadEncoding,
    )));
    assert_eq!(failure, TlsFailure::Rejected(Cert::BadEncoding.to_string()));
}

#[test]
fn a_failed_handshake_is_not_a_certificate_problem() {
    let error = rustls::Error::General("the server sent nonsense".to_owned());
    assert_eq!(
        classify(&wrapped(error.clone())),
        TlsFailure::Handshake(error.to_string())
    );
    let failure = classify(&io::Error::new(io::ErrorKind::ConnectionReset, "reset"));
    assert!(matches!(failure, TlsFailure::Handshake(_)), "{failure:?}");
}

#[test]
fn a_stalled_handshake_is_a_timeout() {
    assert_eq!(
        classify(&io::Error::new(io::ErrorKind::TimedOut, "too slow")),
        TlsFailure::Timeout
    );
}

#[test]
fn a_failure_knows_its_stage_and_reason() {
    let cases: [(Failure, Stage, &str); 8] = [
        (
            Failure::Dns(DnsFailure::NotFound),
            Stage::Dns,
            "DnsNotResolved",
        ),
        (Failure::Tcp(TcpFailure::Refused), Stage::Tcp, "TcpRefused"),
        (Failure::Tls(TlsFailure::Expired), Stage::Tls, "TlsExpired"),
        (
            Failure::Tls(TlsFailure::Untrusted),
            Stage::Tls,
            "TlsUntrusted",
        ),
        (
            Failure::Tls(TlsFailure::HostnameMismatch),
            Stage::Tls,
            "TlsHostnameMismatch",
        ),
        (
            Failure::Tls(TlsFailure::NotYetValid),
            Stage::Tls,
            "TlsNotYetValid",
        ),
        (
            Failure::Http(HttpFailure::Timeout),
            Stage::Http,
            "HttpTimeout",
        ),
        (
            Failure::Tcp(TcpFailure::Other("no route".to_owned())),
            Stage::Tcp,
            "TcpUnreachable",
        ),
    ];
    for (failure, stage, reason) in cases {
        assert_eq!(failure.stage(), stage, "{failure}");
        assert_eq!(failure.reason(), reason, "{failure}");
        assert!(failure.to_string().starts_with(stage.as_str()), "{failure}");
    }
}

#[test]
fn a_client_configuration_is_built_with_the_one_provider() {
    // The provider of the binary is passed in, so no process-level default
    // is looked up.
    let config = client_config(rustls::RootCertStore::empty());
    // HTTP/1.1 only: nothing is offered for ALPN.
    assert!(config.alpn_protocols.is_empty());
}
