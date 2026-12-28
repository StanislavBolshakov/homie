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

#[test]
fn a_report_of_a_tcp_route_looks_at_no_certificate() {
    let report = Report::plain(
        Duration::ZERO,
        Ok(ProbeOutcome::Connected { port: 22, ready: 1 }),
    );
    assert!(report.ready());
    assert_eq!(report.reason(), "Connected");
    assert_eq!(
        report.message(),
        "the entry point accepts a connection on port 22, and 1 endpoint of the Service is ready"
    );
}

#[test]
fn the_endpoints_of_a_tcp_route_are_a_stage_with_its_reasons() {
    use crate::readiness::Stage;
    use crate::readiness::endpoints::EndpointFailure;
    let service = ("git".to_owned(), "forgejo-ssh".to_owned());
    let not_ready = Failure::Endpoints(EndpointFailure::NotReady {
        namespace: service.0.clone(),
        service: service.1.clone(),
        total: 2,
    });
    assert_eq!(not_ready.stage(), Stage::Endpoints);
    assert_eq!(not_ready.reason(), "NoReadyEndpoints");
    assert_eq!(
        not_ready.to_string(),
        "endpoints: the Service git/forgejo-ssh has not one endpoint ready out of 2"
    );
    assert_eq!(
        Failure::Endpoints(EndpointFailure::None {
            namespace: service.0.clone(),
            service: service.1.clone(),
        })
        .reason(),
        "NoReadyEndpoints"
    );
    assert_eq!(
        Failure::Endpoints(EndpointFailure::Unavailable {
            namespace: service.0,
            service: service.1,
            reason: "timeout".to_owned(),
        })
        .reason(),
        "EndpointsUnavailable"
    );
    assert_eq!(Stage::Endpoints.as_str(), "endpoints");
    // None of it is ready.
    assert!(
        !report(
            Err(Failure::Endpoints(EndpointFailure::NotReady {
                namespace: "git".to_owned(),
                service: "forgejo-ssh".to_owned(),
                total: 1,
            })),
            true
        )
        .ready()
    );
}
