//! What an answer of the router means for the next pass, and what a request
//! that got no answer says.

use reqwest::StatusCode;

use crate::providers::mikrotik::rest::{self, Judged, Reply};

fn reply(status: u16, body: &str) -> Reply {
    Reply {
        status: StatusCode::from_u16(status).expect("a status"),
        body: body.to_owned(),
    }
}

/// The error of an answer, as the condition will show it.
fn failure(status: u16, body: &str) -> (String, String) {
    let error = rest::judge(&reply(status, body))
        .failure()
        .expect("the answer is a failure");
    let reason = error.reason().to_owned();
    (reason, error.message())
}

#[test]
fn a_success_is_a_success_and_a_404_is_a_record_that_went_away() {
    assert_eq!(rest::judge(&reply(200, "[]")), Judged::Done);
    assert_eq!(rest::judge(&reply(201, r#"{".id":"*1"}"#)), Judged::Done);
    assert_eq!(rest::judge(&reply(204, "")), Judged::Done);
    assert_eq!(
        rest::judge(&reply(404, r#"{"error":404,"message":"Not Found"}"#)),
        Judged::Gone
    );
    assert!(Judged::Done.failure().is_none());
    assert!(Judged::Gone.failure().is_none());
}

#[test]
fn a_user_that_was_not_accepted_and_a_missing_policy_do_not_get_a_retry() {
    let (reason, message) = failure(401, "");
    assert_eq!(reason, "AuthenticationFailed");
    assert!(message.contains("no reason in the answer"), "{message}");

    let (reason, message) = failure(401, r#"{"error":401,"message":"Unauthorized"}"#);
    assert_eq!(reason, "AuthenticationFailed");
    assert!(message.contains("Unauthorized"), "{message}");

    let html = "<html><head><title>403 Forbidden</title></head></html>";
    let (reason, message) = failure(403, html);
    assert_eq!(reason, "PermissionDenied");
    assert!(message.contains("403: <html>"), "{message}");
}

#[test]
fn a_500_that_names_a_missing_policy_is_permanent_and_every_other_500_passes() {
    for detail in ["std failure: not allowed (9)", "not enough permissions (9)"] {
        let (reason, message) = failure(
            500,
            &format!(r#"{{"detail":"{detail}","error":500,"message":"Internal Server Error"}}"#),
        );
        assert_eq!(reason, "PermissionDenied", "{detail}");
        assert!(message.contains(detail), "{message}");
    }
    let (reason, message) = failure(503, r#"{"detail":"no memory","error":503}"#);
    assert_eq!(reason, "Failed");
    assert!(
        message.contains("MikroTik") && message.contains("503") && message.contains("no memory"),
        "{message}"
    );
    assert!(
        rest::judge(&reply(502, ""))
            .failure()
            .expect("a failure")
            .is_retryable()
    );
}

#[test]
fn a_request_that_waited_too_long_passes_and_every_other_400_does_not() {
    let (reason, message) = failure(
        400,
        r#"{"detail":"Session closed","error":400,"message":"Bad Request"}"#,
    );
    assert_eq!(reason, "Failed");
    assert!(message.contains("closed the session"), "{message}");

    let (reason, message) = failure(
        400,
        r#"{"detail":"no such command or directory (x)","error":400,"message":"Bad Request"}"#,
    );
    assert_eq!(reason, "Failed");
    assert!(
        message.contains("400: no such command or directory (x)"),
        "{message}"
    );

    let (reason, _) = failure(415, "");
    assert_eq!(reason, "Failed");

    // The router tells of a rate it would rather keep: a 4xx is permanent,
    // and the next pass comes around all the same.
    let (reason, _) = failure(429, r#"{"error":429,"message":"Too Many Requests"}"#);
    assert_eq!(reason, "Failed");
    assert!(
        !rest::judge(&reply(429, ""))
            .failure()
            .unwrap()
            .is_retryable()
    );
}

#[test]
fn the_reason_of_a_body_is_its_detail_then_its_message_then_itself() {
    assert_eq!(
        rest::detail(
            r#"{"detail":"failure: already have such entry","error":400,"message":"Bad Request"}"#
        ),
        "failure: already have such entry"
    );
    assert_eq!(
        rest::detail(r#"{"message":"Not Found","error":404}"#),
        "Not Found"
    );
    assert_eq!(rest::detail(r#"{"error":404}"#), "404");
    assert_eq!(
        rest::detail("<html>\n  <body>Forbidden</body>\r\n</html>"),
        "<html> <body>Forbidden</body> </html>"
    );
    let long = "x".repeat(500);
    assert_eq!(rest::detail(&long).chars().count(), 200);
    assert_eq!(rest::detail(""), "");
}

#[test]
fn a_request_that_got_no_answer_is_judged_by_the_words_of_the_client() {
    // Each branch, by what the client says: the certificate, the time, the
    // handshake the router closed, and everything else as it was.
    let untrusted =
        "error sending request: client error (Connect): invalid peer certificate: UnknownIssuer";
    let error = rest::unanswered(untrusted, false);
    assert_eq!(error.reason(), "Failed");
    assert!(!error.is_retryable());
    assert!(error.message().contains("the router:"), "{error}");

    let error = rest::unanswered("operation timed out", true);
    assert!(error.is_retryable());
    assert_eq!(error.message(), "MikroTik: no answer within the timeout");

    let closed = "error sending request: client error (Connect): tls handshake eof";
    let error = rest::unanswered(closed, false);
    assert!(error.is_retryable(), "{error}");
    let message = error.message();
    assert!(
        message.contains("does not accept the address this comes from"),
        "{message}"
    );
    assert!(
        message.ends_with(closed),
        "the words of the client stay: {message}"
    );
    assert!(
        !message.contains("no answer within the timeout"),
        "{message}"
    );

    let reset = "error sending request: connection reset by peer";
    let error = rest::unanswered(reset, false);
    assert!(error.is_retryable());
    assert_eq!(error.message(), format!("MikroTik: {reset}"));
}

#[test]
fn the_url_of_a_record_keeps_the_asterisk_as_it_is() {
    let menu = reqwest::Url::parse("https://192.0.2.1/rest/ip/dns/static").unwrap();
    assert_eq!(
        rest::url_of(&menu, "*1A").expect("an id").as_str(),
        "https://192.0.2.1/rest/ip/dns/static/*1A"
    );
    let error = rest::url_of(&menu, "1").expect_err("not an id of the router");
    assert_eq!(error.reason(), "Failed");
    let error = rest::url_of(&menu, "*1/..").expect_err("a path in the id");
    assert_eq!(error.reason(), "Failed");
}

#[test]
fn the_defects_of_a_certificate_are_worded_as_rustls_words_them() {
    use std::time::Duration;

    use crate::readiness::tls::TlsFailure;
    use rustls::pki_types::{ServerName, UnixTime};
    use rustls::{CertificateError as Cert, Error as TlsError};

    // What the client hands on: its own words around those of the handshake.
    let defect = |error: &TlsError| {
        rest::defect(&format!(
            "error sending request: client error (Connect): {error}"
        ))
    };
    let now = || UnixTime::since_unix_epoch(Duration::from_secs(1_800_000_000));
    let name = || ServerName::try_from("git.example.com".to_owned()).unwrap();

    // Each defect twice: as the error says it, and as the validator says it
    // once it checked a time or a name, which is what a handshake yields.
    let cases = [
        (
            TlsError::InvalidCertificate(Cert::UnknownIssuer),
            TlsFailure::Untrusted,
        ),
        (
            TlsError::InvalidCertificate(Cert::Expired),
            TlsFailure::Expired,
        ),
        (
            TlsError::InvalidCertificate(Cert::ExpiredContext {
                not_after: now(),
                time: now(),
            }),
            TlsFailure::Expired,
        ),
        (
            TlsError::InvalidCertificate(Cert::NotValidYet),
            TlsFailure::NotYetValid,
        ),
        (
            TlsError::InvalidCertificate(Cert::NotValidYetContext {
                not_before: now(),
                time: now(),
            }),
            TlsFailure::NotYetValid,
        ),
        (
            TlsError::InvalidCertificate(Cert::NotValidForName),
            TlsFailure::HostnameMismatch,
        ),
        (
            TlsError::InvalidCertificate(Cert::NotValidForNameContext {
                expected: name(),
                presented: vec!["other.example.com".to_owned()],
            }),
            TlsFailure::HostnameMismatch,
        ),
    ];
    for (error, expected) in cases {
        assert_eq!(defect(&error), Some(expected), "{error}");
    }

    // What is not a defect of the certificate is not read as one.
    assert_eq!(defect(&TlsError::General("no TLS".to_owned())), None);
    assert_eq!(rest::defect("connection reset by peer"), None);
    assert_eq!(rest::defect(""), None);
}
