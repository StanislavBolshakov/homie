//! The provider of MikroTik against the stand-in for its REST API: what
//! every failure means for the next pass, that nothing is written on a
//! failure, and what happens when a record goes away under a write.

mod common;

use std::time::{Duration, Instant};

use common::mikrotik::{Lab, OTHER, VIP, owner, reconcile};
use common::router::Router;
use homie::planner::dns::Decision;
use homie::providers::ProviderError;
use homie::providers::mikrotik::MikroTik;

const NAME: &str = "git.home.example.com";

fn marker_of(uid: &str) -> String {
    owner(uid).marker()
}

/// The error of a reconciliation, as the condition will show it.
async fn refused(provider: &MikroTik, label: &str) -> ProviderError {
    let result = reconcile(provider, label, "uid-1", Some(VIP)).await;
    match result {
        Err(error) => error,
        Ok((decision, _)) => panic!("the router refuses: {decision:?}"),
    }
}

#[tokio::test]
async fn a_user_that_is_not_accepted_and_a_missing_policy_get_no_retry() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);
    let refused_by = |status: u16, detail: &str| {
        format!(r#"{{"detail":"{detail}","error":{status},"message":"Error"}}"#)
    };

    // The read passes. The write is refused: the group of the user has no `write`.
    router.fail(
        2,
        "500 Internal Server Error",
        &refused_by(500, "not enough permissions (9)"),
    );
    let error = refused(&provider, "git").await;
    assert_eq!(error.reason(), "PermissionDenied");
    assert!(!error.is_retryable());
    assert!(
        error.message().contains("not enough permissions (9)"),
        "{error}"
    );
    assert_eq!(router.writes(), 1, "one write was tried");
    assert!(router.records(NAME).is_empty(), "and nothing was written");

    // The group has `rest-api` and not `api`.
    router.fail(
        1,
        "500 Internal Server Error",
        &refused_by(500, "std failure: not allowed (9)"),
    );
    assert_eq!(refused(&provider, "git").await.reason(), "PermissionDenied");

    // The REST API is off for HTTPS: an HTML page.
    router.fail(
        1,
        "403 Forbidden",
        "<html><body>403 Forbidden</body></html>",
    );
    assert_eq!(refused(&provider, "git").await.reason(), "PermissionDenied");

    // A request the router refuses for good.
    router.fail(
        1,
        "400 Bad Request",
        r#"{"detail":"invalid value for argument address","error":400,"message":"Bad Request"}"#,
    );
    let error = refused(&provider, "git").await;
    assert_eq!(error.reason(), "Failed");
    assert!(!error.is_retryable());
    assert!(
        error
            .message()
            .contains("400: invalid value for argument address"),
        "{error}"
    );

    // The password changed on the router: the user is refused from now on.
    router.change_password();
    let error = refused(&provider, "git").await;
    assert_eq!(error.reason(), "AuthenticationFailed");
    assert!(!error.is_retryable());
    assert!(error.message().contains("Unauthorized"), "{error}");

    // No message ever carries the password.
    assert!(!format!("{error}").contains(common::router::PASSWORD));
}

#[tokio::test]
async fn a_failure_that_passes_and_a_router_that_is_closed_or_busy_are_retryable() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 2);

    router.fail(
        1,
        "500 Internal Server Error",
        r#"{"detail":"no memory","error":500,"message":"Internal Server Error"}"#,
    );
    let error = refused(&provider, "git").await;
    assert_eq!(error.reason(), "Failed");
    assert!(error.is_retryable());
    assert!(error.message().contains("500: no memory"), "{error}");

    // The request waited behind another of the same user.
    router.fail(
        1,
        "400 Bad Request",
        r#"{"detail":"Session closed","error":400,"message":"Bad Request"}"#,
    );
    assert!(refused(&provider, "git").await.is_retryable());

    // Nobody listens there.
    let closed = MikroTik::new(
        &lab.section(
            &format!("https://127.0.0.1:{}", common::closed_port().await),
            2,
            true,
        ),
        300,
    )
    .expect("the provider starts");
    assert!(refused(&closed, "git").await.is_retryable());

    // The router reads the request and never answers: retryable, in the bound.
    router.stall();
    let started = Instant::now();
    let error = refused(&provider, "git").await;
    assert!(error.is_retryable());
    assert!(error.message().contains("timeout"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the bound holds: {:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn a_menu_that_is_not_a_list_of_records_is_refused_for_good() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);

    // The menu answers 200 with an object where the list of records should
    // be. A record homie cannot read is not guessed at: refused for good,
    // and nothing is written.
    router.fail(1, "200 OK", r#"{"error":400,"message":"no such menu"}"#);
    let error = refused(&provider, "git").await;
    assert_eq!(error.reason(), "Failed");
    assert!(!error.is_retryable());
    assert!(error.message().contains("not JSON"), "{error}");
    assert_eq!(router.writes(), 0);
}

#[tokio::test]
async fn a_router_that_closes_the_handshake_is_retryable_and_names_the_usual_cause() {
    let lab = Lab::shared();

    // The server takes the connection and closes it in the handshake.
    let closing = common::tcp_server_that_closes_in_the_handshake().await;
    let provider = MikroTik::new(&lab.section(&format!("https://{closing}"), 5, true), 300)
        .expect("the provider starts");
    let error = refused(&provider, "git").await;
    assert!(error.is_retryable(), "{error}");
    assert!(
        error
            .message()
            .contains("does not accept the address this comes from"),
        "{error}"
    );
    assert!(error.message().contains("The client said:"), "{error}");
}

#[tokio::test]
async fn a_certificate_nobody_trusts_is_refused_before_any_request_is_sent() {
    let lab = Lab::shared();
    let router = lab.router().await;
    // Without `caFile` only the system roots are trusted, and the CA of the
    // test is not among them.
    let provider =
        MikroTik::new(&lab.section(&router.url(), 5, false), 300).expect("the provider starts");
    let error = refused(&provider, "git").await;
    assert_eq!(error.reason(), "Failed");
    assert!(!error.is_retryable(), "{error}");
    assert!(router.requests().is_empty(), "no credential left the pod");
}

#[tokio::test]
async fn a_record_that_went_away_under_a_write_is_read_again() {
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);

    // Our record under an old UID: an adoption is a PATCH. The router answers
    // once that no record has the id: the name is read again, then adopted.
    router.seed(
        NAME,
        "192.0.2.11",
        &common::mikrotik::owner("uid-0").marker(),
    );
    gone(&router, 2);
    assert_eq!(
        reconcile(&provider, "git", "uid-1", Some(VIP))
            .await
            .unwrap(),
        (Decision::InSync, true)
    );
    // A read, a PATCH that meets no record, a read, the adoption, the address.
    assert_eq!(router.requests().len(), 5);

    // Three times is not a coincidence: a conflict, and nothing more is sent.
    let goes = "goes.home.example.com";
    router.seed(
        goes,
        "192.0.2.12",
        &common::mikrotik::owner("uid-1").marker(),
    );
    for number in [2, 4, 6] {
        gone(&router, number);
    }
    let (decision, changed) = reconcile(&provider, "goes", "uid-1", Some(OTHER))
        .await
        .unwrap();
    let Decision::Conflict(text) = &decision else {
        panic!("a conflict: {decision:?}")
    };
    assert!(text.contains("went away 3 times"), "{text}");
    assert!(!changed);
    assert_eq!(router.requests().len(), 11);
    assert_eq!(
        router.records(goes),
        [("192.0.2.12".to_owned(), marker_of("uid-1"))]
    );

    // A `404` to a `PUT` is not a record that went away: there is no such menu.
    gone(&router, 2);
    let error = refused(&provider, "fresh").await;
    assert_eq!(error.reason(), "Failed");
    assert!(error.message().contains("no menu"), "{error}");
}

/// The request number `nth` of those still to come meets no record.
fn gone(router: &Router, nth: usize) {
    router.fail(
        nth,
        "404 Not Found",
        r#"{"error":404,"message":"Not Found"}"#,
    );
}
