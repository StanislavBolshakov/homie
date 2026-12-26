use std::time::Duration;

use crate::readiness::tcp::TcpFailure;
use crate::readiness::{Failure, ProbeOutcome, Report};

fn report(result: Result<ProbeOutcome, Failure>, certificate_verified: bool) -> Report {
    Report {
        elapsed: Duration::ZERO,
        result,
        certificate_verified,
    }
}

#[test]
fn a_verified_route_says_nothing_about_the_certificate() {
    let report = report(Ok(ProbeOutcome::Served { status: 200 }), true);
    assert!(report.ready());
    assert_eq!(report.message(), "the route answers with status 200");
}

#[test]
fn a_route_found_ready_with_insecure_tls_says_so() {
    let report = report(Ok(ProbeOutcome::Served { status: 200 }), false);
    assert!(report.ready());
    assert_eq!(
        report.message(),
        "the route answers with status 200 (the certificate was not verified: readiness.insecureTLS)"
    );
}

#[test]
fn a_failure_says_what_failed() {
    let report = report(Err(Failure::Tcp(TcpFailure::Refused)), false);
    assert!(!report.ready());
    assert_eq!(report.message(), "tcp: connection refused");
}
