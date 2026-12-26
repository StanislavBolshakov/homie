//! `ProviderError`: the reason of the condition, the message, and what may
//! be retried. What an error of the API server is sorted into.

use kube::core::Status;

use crate::providers::{ProviderError, from_kube};

fn status(code: u16) -> kube::Error {
    kube::Error::Api(
        Status {
            status: None,
            code,
            message: "the request was refused".to_owned(),
            metadata: None,
            reason: "Forbidden".to_owned(),
            details: None,
        }
        .boxed(),
    )
}

#[test]
fn a_retryable_error_may_be_tried_again_and_has_the_reason_of_a_failure() {
    let error = ProviderError::Retryable("CoreDNS did not answer in time".to_owned());
    assert!(error.is_retryable());
    assert_eq!(error.reason(), "Failed");
    assert_eq!(error.message(), "CoreDNS did not answer in time");
    assert_eq!(error.to_string(), "CoreDNS did not answer in time");
}

#[test]
fn a_permanent_error_carries_the_reason_of_the_condition_and_is_not_retried() {
    let error = ProviderError::permanent(
        "AuthenticationFailed",
        "the key is not the one of the server",
    );
    assert!(!error.is_retryable());
    assert_eq!(error.reason(), "AuthenticationFailed");
    assert_eq!(error.message(), "the key is not the one of the server");
    assert_eq!(
        error.to_string(),
        "AuthenticationFailed: the key is not the one of the server"
    );
}

#[test]
fn a_refusal_of_the_api_server_is_permanent_and_any_other_of_its_errors_is_not() {
    for code in [401, 403, 404, 409, 422] {
        let error = from_kube(status(code));
        assert!(!error.is_retryable(), "{code}");
        assert_eq!(error.reason(), "Failed", "{code}");
        assert!(error.message().contains("the API server refused"), "{code}");
    }
    let error = from_kube(status(500));
    assert!(error.is_retryable());
    assert_eq!(error.reason(), "Failed");
    assert!(
        error
            .message()
            .starts_with("ApiError: the request was refused"),
        "{}",
        error.message()
    );
}

#[test]
fn every_other_class_of_an_error_of_the_api_stays_retryable() {
    // A 429 is the API server saying "later". A 410 Gone clears with a
    // request of its own.
    for code in [400, 408, 410, 429, 500, 503] {
        let error = from_kube(status(code));
        assert!(error.is_retryable(), "{code}");
        assert_eq!(error.reason(), "Failed", "{code}");
    }
    use kube::Error;
    let transport = Error::Service(Box::new(std::io::Error::other("the connection broke")));
    assert!(from_kube(transport).is_retryable(), "a transport error");
    let reading = Error::ReadEvents(std::io::Error::other("the watch broke"));
    assert!(from_kube(reading).is_retryable(), "a broken watch");
    let body = Error::SerdeError(serde_json::from_str::<serde_json::Value>("").unwrap_err());
    assert!(from_kube(body).is_retryable(), "an unreadable answer");
    let text = Error::FromUtf8(String::from_utf8(vec![0xff]).unwrap_err());
    assert!(from_kube(text).is_retryable(), "a body in no encoding");
    let built = Error::BuildRequest(kube::core::request::Error::Validation("no name".to_owned()));
    assert!(from_kube(built).is_retryable(), "a request not built");
    assert!(from_kube(Error::LinesCodecMaxLineLengthExceeded).is_retryable());
}

/// A `hyper::Error` as the client of the API server meets one: a peer that
/// answers what is not HTTP at all.
async fn garbage_answered() -> hyper::Error {
    use http_body_util::Full;
    use hyper_util::rt::TokioIo;
    use tokio::net::TcpStream;

    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("a port");
    let address = listener.local_addr().expect("the address");
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("a client");
        let mut request = [0u8; 4];
        let _ = tokio::io::AsyncReadExt::read(&mut stream, &mut request).await;
        let _ = tokio::io::AsyncWriteExt::write_all(
            &mut stream,
            b"garbage
",
        )
        .await;
    });
    let stream = TcpStream::connect(address).await.expect("the server");
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .expect("a connection");
    tokio::spawn(connection);
    let request = hyper::Request::builder()
        .uri("/")
        .body(Full::new(bytes::Bytes::new()))
        .expect("a request");
    sender
        .send_request(request)
        .await
        .expect_err("the server answered garbage")
}

#[tokio::test]
async fn a_word_of_the_wire_that_is_no_answer_stays_retryable() {
    let error = from_kube(kube::Error::HyperError(garbage_answered().await));
    assert!(error.is_retryable());
    assert_eq!(error.reason(), "Failed");
    assert!(
        error.message().contains("HyperError"),
        "{}",
        error.message()
    );
}
