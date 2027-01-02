//! A connection whose request never comes whole is closed when the time to
//! read one is over; a request that comes whole is answered, on a connection
//! that stays for the next.

use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Serves an empty answer on a port of the loopback, closing a connection
/// whose request is not whole within `read`, and returns where it listens.
async fn serving(read: Duration) -> SocketAddr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("a port");
    let address = listener.local_addr().expect("the address");
    let server = Arc::new(crate::http::server(read));
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let server = Arc::clone(&server);
            tokio::spawn(async move {
                let _ = server
                    .serve_connection(
                        TokioIo::new(stream),
                        service_fn(|_request: Request<Incoming>| async {
                            Ok::<_, Infallible>(Response::new(Full::new(Bytes::new())))
                        }),
                    )
                    .await;
            });
        }
    });
    address
}

/// Reads what the server says on `stream` until it closes the connection.
async fn closed(stream: &mut TcpStream) -> usize {
    tokio::time::timeout(Duration::from_secs(5), stream.read(&mut [0u8; 1]))
        .await
        .expect("the connection is closed")
        .expect("a read")
}

#[tokio::test]
async fn a_connection_whose_request_never_comes_whole_is_closed() {
    let address = serving(Duration::from_millis(200)).await;

    // One that says nothing: closed, and not before the time to read.
    let mut silent = TcpStream::connect(address).await.expect("the server");
    let began = Instant::now();
    assert_eq!(closed(&mut silent).await, 0);
    assert!(
        began.elapsed() >= Duration::from_millis(200),
        "{} ms",
        began.elapsed().as_millis()
    );

    // One that brings half a request.
    let mut half = TcpStream::connect(address).await.expect("the server");
    half.write_all(b"GET / HTTP/1.1\r\nHost: ")
        .await
        .expect("half a request");
    assert_eq!(closed(&mut half).await, 0);

    // A request that comes whole is answered, and the connection stays for
    // the next one.
    let stream = TcpStream::connect(address).await.expect("the server");
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .expect("a connection");
    tokio::spawn(connection);
    for _ in 0..2 {
        let request = Request::builder()
            .uri("/")
            .body(Full::new(Bytes::new()))
            .expect("a request");
        let response = tokio::time::timeout(Duration::from_secs(5), sender.send_request(request))
            .await
            .expect("the connection lives")
            .expect("an answer");
        assert_eq!(response.status(), StatusCode::OK);
        response.into_body().collect().await.expect("the body");
    }
}
