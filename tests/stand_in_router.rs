//! The stand-in for RouterOS: what `Router::fail` scripts for the requests
//! still to come, when two failures name the same of them.

mod common;

use common::mikrotik::{Lab, VIP, reconcile};
use homie::planner::dns::Decision;
use homie::providers::ProviderError;
use homie::providers::mikrotik::MikroTik;

/// The error of a pass whose read of the menu the router refuses.
async fn refused(provider: &MikroTik) -> ProviderError {
    match reconcile(provider, "git", "uid-1", Some(VIP)).await {
        Err(error) => error,
        Ok((decision, _)) => panic!("the router refuses the read: {decision:?}"),
    }
}

#[tokio::test]
async fn two_failures_with_the_same_nth_answer_two_requests_in_a_row() {
    // Two failures, both scripted for the first request still to come,
    // before any request is made. The read of the first pass meets the
    // first failure, and the read of the next pass meets the second.
    let lab = Lab::shared();
    let router = lab.router().await;
    let provider = lab.provider(&router, 5);
    router.fail(
        1,
        "500 Internal Server Error",
        r#"{"detail":"first","error":500,"message":"Error"}"#,
    );
    router.fail(
        1,
        "400 Bad Request",
        r#"{"detail":"second","error":400,"message":"Error"}"#,
    );

    let error = refused(&provider).await;
    assert!(error.message().contains("first"), "{error}");
    assert!(!error.message().contains("second"), "{error}");
    assert_eq!(router.requests().len(), 1, "one read, and it was refused");

    let error = refused(&provider).await;
    assert!(error.message().contains("second"), "{error}");
    assert!(!error.message().contains("first"), "{error}");
    assert_eq!(router.requests().len(), 2, "one read, and it was refused");

    // Both failures are served and gone: the next pass reads the empty menu
    // and creates the record, and no failure answers a later request.
    let (decision, changed) = reconcile(&provider, "git", "uid-1", Some(VIP))
        .await
        .expect("the pass goes through");
    assert_eq!(decision, Decision::InSync);
    assert!(changed);
    assert_eq!(router.writes(), 1);
}
