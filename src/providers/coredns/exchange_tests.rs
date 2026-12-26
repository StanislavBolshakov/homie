//! What an answer to an UPDATE means: the rcode sorted into what the next
//! pass does, and the name the key carries onto the wire.

use hickory_net::proto::op::{Message, OpCode, ResponseCode};
use hickory_net::proto::rr::rdata::tsig::TsigAlgorithm;

use crate::providers::Applied;
use crate::providers::coredns::exchange::{self, Key};

fn answer(code: ResponseCode) -> Message {
    let mut message = Message::response(42, OpCode::Update);
    message.metadata.response_code = code;
    message
}

/// `(reason, retryable)` of a failure, for the assertions below.
fn verdict(answer: &Message) -> (&'static str, bool) {
    let error = exchange::applied(answer).expect_err("the answer is not a success");
    (error.reason(), error.is_retryable())
}

#[test]
fn noerror_is_applied_and_a_raced_prerequisite_is_read_again() {
    assert!(matches!(
        exchange::applied(&answer(ResponseCode::NoError)),
        Ok(Applied::Done)
    ));
    for code in [ResponseCode::YXRRSet, ResponseCode::NXRRSet] {
        assert!(
            matches!(exchange::applied(&answer(code)), Ok(Applied::Raced)),
            "{code:?}"
        );
    }
}

#[test]
fn a_refusal_and_an_unauthenticated_update_are_permanent_and_named() {
    let error = exchange::applied(&answer(ResponseCode::Refused)).expect_err("refused");
    assert_eq!(error.reason(), "PermissionDenied");
    assert!(!error.is_retryable());
    assert!(error.message().contains("`allow` rule"), "{error}");

    let error = exchange::applied(&answer(ResponseCode::NotAuth)).expect_err("not auth");
    assert_eq!(error.reason(), "AuthenticationFailed");
    assert!(!error.is_retryable());
    assert!(error.message().contains("the key"), "{error}");
}

#[test]
fn every_other_answer_of_the_server_may_be_tried_again() {
    for code in [
        ResponseCode::ServFail,
        ResponseCode::NXDomain,
        ResponseCode::NotImp,
        ResponseCode::FormErr,
        ResponseCode::NotZone,
        ResponseCode::YXDomain,
        ResponseCode::BADSIG,
        ResponseCode::BADTIME,
    ] {
        let (reason, retryable) = verdict(&answer(code));
        assert!(retryable, "{code:?}");
        assert_eq!(reason, "Failed", "{code:?}");
    }
}

#[test]
fn the_key_is_signed_with_hmac_sha256_and_its_name_carries_the_root() {
    let key = Key::new("homie-key.example.com", vec![1, 2, 3]);
    let signer = key.signer();
    assert_eq!(signer.algorithm(), &TsigAlgorithm::HmacSha256);
    assert_eq!(
        signer.signer_name(),
        &hickory_net::proto::rr::Name::from_ascii("homie-key.example.com.").unwrap()
    );
    assert_eq!(signer.fudge(), 300);
}
