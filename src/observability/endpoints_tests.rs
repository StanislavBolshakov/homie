use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Method;
use hyper::Request;
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;

use crate::observability::endpoints::{PORT, Ready, answer, serve};
use crate::observability::metrics;

/// Starts the endpoints on a port of the loopback address, with the
/// recorder of Prometheus, and returns where they are. The recorder is
/// installed once per process: this is the only test that does it.
async fn started() -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("a port for the endpoints");
    let address = listener.local_addr().expect("the address");
    let handle = metrics::install().expect("the recorder");
    tokio::spawn(serve(listener, Ready::default(), handle));
    address
}

/// Asks, and reads the status and the body.
async fn get(address: std::net::SocketAddr, path: &str) -> (hyper::StatusCode, String) {
    let stream = TcpStream::connect(address).await.expect("the endpoints");
    let io = TokioIo::new(stream);
    let (mut sender, connection) = hyper::client::conn::http1::handshake(io)
        .await
        .expect("a connection");
    tokio::spawn(connection);
    let request = Request::builder()
        .uri(path)
        .body(Full::new(Bytes::new()))
        .expect("a request");
    let response = sender.send_request(request).await.expect("an answer");
    let status = response.status();
    let body = response
        .into_body()
        .collect()
        .await
        .expect("the body")
        .to_bytes();
    (status, String::from_utf8_lossy(&body).into_owned())
}

#[test]
fn the_port_is_8080() {
    assert_eq!(PORT, 8080);
}

#[test]
fn every_path_has_its_answer() {
    assert_eq!(
        answer(&Method::GET, "/livez", false, ""),
        (
            hyper::StatusCode::OK,
            "text/plain; charset=utf-8",
            "ok\n".to_owned(),
            None
        )
    );

    let (status, _, body, _) = answer(&Method::GET, "/readyz", false, "");
    assert_eq!(status, hyper::StatusCode::SERVICE_UNAVAILABLE);
    assert!(body.contains("not listed"), "{body}");
    assert_eq!(
        answer(&Method::GET, "/readyz", true, "").0,
        hyper::StatusCode::OK
    );

    let (status, content_type, body, _) = answer(&Method::GET, "/metrics", false, "homie_up 1\n");
    assert_eq!(status, hyper::StatusCode::OK);
    assert!(
        content_type.starts_with("text/plain; version=0.0.4"),
        "{content_type}"
    );
    assert_eq!(body, "homie_up 1\n");

    for path in ["/", "/metrics/", "/livez?verbose", ""] {
        assert_eq!(
            answer(&Method::GET, path, true, "").0,
            hyper::StatusCode::NOT_FOUND,
            "{path}"
        );
    }
}

#[test]
fn get_and_head_alone_are_answered() {
    for path in ["/livez", "/readyz", "/metrics", "/"] {
        let (status, content_type, body, allow) = answer(&Method::POST, path, true, "homie_up 1\n");
        assert_eq!(status, hyper::StatusCode::METHOD_NOT_ALLOWED, "{path}");
        assert_eq!(content_type, "text/plain; charset=utf-8");
        assert_eq!(body, "GET and HEAD alone\n");
        assert_eq!(allow, Some("GET, HEAD"));
        for method in [Method::GET, Method::HEAD] {
            assert_eq!(answer(&method, path, true, "").3, None, "{path}");
        }
    }
}

#[test]
fn ready_is_a_flag_that_is_shared_by_every_clone() {
    let ready = Ready::default();
    assert!(!ready.is());
    let clone = ready.clone();
    ready.set();
    assert!(ready.is());
    assert!(clone.is());
}

#[tokio::test]
async fn idle_connections_do_not_hold_the_endpoints() {
    // A client that connects and says nothing holds its own task, not the
    // one that serves.
    // A recorder of its own.
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("a port for the endpoints");
    let address = listener.local_addr().expect("the address");
    let recorder = metrics_exporter_prometheus::PrometheusBuilder::new()
        .build_recorder()
        .handle();
    tokio::spawn(serve(listener, Ready::default(), recorder));
    let mut idle = Vec::new();
    for _ in 0..8 {
        idle.push(TcpStream::connect(address).await.expect("a connection"));
    }
    let (status, _) = get(address, "/livez").await;
    assert_eq!(status, hyper::StatusCode::OK);
    drop(idle);
}

#[tokio::test]
async fn the_endpoints_are_served_over_plain_http() {
    let address = started().await;
    assert_eq!(
        get(address, "/livez").await,
        (hyper::StatusCode::OK, "ok\n".to_owned())
    );
    let (status, body) = get(address, "/readyz").await;
    assert_eq!(status, hyper::StatusCode::SERVICE_UNAVAILABLE);
    assert!(body.contains("not listed"), "{body}");
    // What was counted is rendered in the text format of Prometheus.
    metrics::managed(metrics::Kind::Record, metrics::Provider::CoreDns, 2);
    metrics::reconciled(metrics::Verdict::Ok);
    let (status, body) = get(address, "/metrics").await;
    assert_eq!(status, hyper::StatusCode::OK);
    assert!(
        body.contains(r#"homie_managed_resources{kind="record",provider="coredns"} 2"#),
        "{body}"
    );
    // A series comes with its type, as the text format asks.
    assert!(
        body.contains("# TYPE homie_managed_resources gauge"),
        "{body}"
    );
    assert!(
        body.contains(r#"homie_reconciliations_total{result="ok"}"#),
        "{body}"
    );
    assert_eq!(get(address, "/nope").await.0, hyper::StatusCode::NOT_FOUND);

    // A connection is held open: the second request rides the first one.
    let stream = TcpStream::connect(address).await.expect("the endpoints");
    let io = TokioIo::new(stream);
    let (mut sender, connection) = hyper::client::conn::http1::handshake(io)
        .await
        .expect("a connection");
    tokio::spawn(connection);
    for _ in 0..2 {
        let request = Request::builder()
            .uri("/livez")
            .body(Full::new(Bytes::new()))
            .expect("a request");
        let response = tokio::time::timeout(Duration::from_secs(5), sender.send_request(request))
            .await
            .expect("the connection lives")
            .expect("an answer");
        assert_eq!(response.status(), hyper::StatusCode::OK);
        response.into_body().collect().await.expect("the body");
    }
}
