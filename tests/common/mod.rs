//! What the integration tests share: the servers of this process, which
//! answer the way Traefik and a DNS server do, and the certificates they
//! serve ([`certs`]). Everything runs in this process.
//!
//! Several test binaries share this module, and each uses part of it.
#![allow(dead_code)]

pub mod address;
pub mod certs;
pub mod coredns;
pub mod fake_api;
pub mod fake_serve;
pub mod mikrotik;
pub mod pass;
pub mod records;
pub mod router;

pub use certs::{Fixture, fixture, issue, server_config};

use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use hickory_net::proto::op::{Message, OpCode, ResponseCode};
use hickory_net::proto::rr::rdata::a::A;
use hickory_net::proto::rr::{RData, Record};
use rustls::ServerConfig;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

/// The hostname a certificate is issued for, and the one the check asks for.
pub const HOSTNAME: &str = "git.example.com";
/// A hostname no certificate of the fixture is issued for.
pub const OTHER_HOSTNAME: &str = "other.example.com";
/// The address the DNS server hands out and the servers listen on.
pub const VIP: Ipv4Addr = Ipv4Addr::LOCALHOST;

/// An HTTP/1.1 response with an exact `Content-Length`.
pub fn response(status: &str, headers: &[&str], body: &str) -> Vec<u8> {
    let mut text = format!("HTTP/1.1 {status}\r\n");
    for header in headers {
        text.push_str(header);
        text.push_str("\r\n");
    }
    text.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    text.into_bytes()
}

/// What Traefik answers when no route matched: the 404 of Go's `http.NotFoundHandler()`.
pub fn traefik_not_found() -> Vec<u8> {
    response(
        "404 Not Found",
        &[
            "Content-Type: text/plain; charset=utf-8",
            "X-Content-Type-Options: nosniff",
        ],
        "404 page not found\n",
    )
}

async fn accept_loop<F, Fut>(listener: TcpListener, handler: F)
where
    F: Fn(TcpStream) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(handler(stream));
        }
    });
}

async fn listen() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind(SocketAddr::from((VIP, 0))).await.unwrap();
    let address = listener.local_addr().unwrap();
    (listener, address)
}

/// Reads one request up to the end of its headers.
async fn read_request<IO: AsyncRead + Unpin>(io: &mut IO) -> Result<(), ()> {
    let mut buffer = vec![0u8; 8192];
    let mut used = 0;
    loop {
        let read = io.read(&mut buffer[used..]).await.map_err(|_| ())?;
        if read == 0 {
            return Err(());
        }
        used += read;
        let end_of_headers = buffer[..used]
            .windows(4)
            .any(|window| window == b"\r\n\r\n");
        if end_of_headers || used == buffer.len() {
            return Ok(());
        }
    }
}

/// A TLS server that reads one request and answers with `response`.
pub async fn tls_server(config: Arc<ServerConfig>, response: Vec<u8>) -> SocketAddr {
    let (listener, address) = listen().await;
    accept_loop(listener, move |stream| {
        let (acceptor, response) = (TlsAcceptor::from(Arc::clone(&config)), response.clone());
        async move {
            let Ok(mut tls) = acceptor.accept(stream).await else {
                return;
            };
            if read_request(&mut tls).await.is_err() {
                return;
            }
            let _ = tls.write_all(&response).await;
            let _ = tls.shutdown().await;
        }
    })
    .await;
    address
}

/// A TLS server that completes the handshake, reads the request and never answers.
pub async fn tls_server_that_stalls(config: Arc<ServerConfig>) -> SocketAddr {
    let (listener, address) = listen().await;
    accept_loop(listener, move |stream| {
        let acceptor = TlsAcceptor::from(Arc::clone(&config));
        async move {
            let Ok(mut tls) = acceptor.accept(stream).await else {
                return;
            };
            let _ = read_request(&mut tls).await;
            std::future::pending::<()>().await;
        }
    })
    .await;
    address
}

/// A server that accepts connections and never says a word.
pub async fn tcp_server_that_stalls() -> SocketAddr {
    let (listener, address) = listen().await;
    accept_loop(listener, |stream| async move {
        let _held = stream;
        std::future::pending::<()>().await;
    })
    .await;
    address
}

/// A server that takes a connection, reads the greeting of TLS and closes
/// it there: the client sees the connection end in the handshake.
pub async fn tcp_server_that_closes_in_the_handshake() -> SocketAddr {
    let (listener, address) = listen().await;
    accept_loop(listener, |mut stream| async move {
        let mut greeting = [0u8; 4096];
        let _ = stream.read(&mut greeting).await;
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    })
    .await;
    address
}

/// A server that speaks plain HTTP where TLS is expected. Like a real one, it
/// answers a TLS greeting with `400 Bad Request` and closes.
pub async fn plain_http_server(answer: Vec<u8>) -> SocketAddr {
    let (listener, address) = listen().await;
    accept_loop(listener, move |mut stream| {
        let answer = answer.clone();
        async move {
            let mut first = [0u8; 1];
            if stream.peek(&mut first).await.is_err() {
                return;
            }
            // A TLS greeting starts with 0x16. Anything else is read as a request.
            if first[0] == 0x16 {
                let _ = stream
                    .write_all(&response("400 Bad Request", &[], "Bad Request\n"))
                    .await;
                let _ = stream.shutdown().await;
                return;
            }
            if read_request(&mut stream).await.is_err() {
                return;
            }
            let _ = stream.write_all(&answer).await;
            let _ = stream.shutdown().await;
        }
    })
    .await;
    address
}

/// Ports below the range the kernel hands out to a listener that asks for
/// any port: a server of another test cannot be given one of them.
const CLOSED_PORT_CANDIDATES: [u16; 4] = [9612, 9613, 9614, 9615];

/// A port nothing listens on. Not a port that was bound and let go: the
/// kernel hands such a port to the next listener that asks. The first
/// candidate of [`CLOSED_PORT_CANDIDATES`] that refuses a connection is
/// the port of the test.
pub async fn closed_port() -> u16 {
    for port in CLOSED_PORT_CANDIDATES {
        let refused = match TcpStream::connect(SocketAddr::from((VIP, port))).await {
            Err(error) => error.kind() == std::io::ErrorKind::ConnectionRefused,
            Ok(_) => false,
        };
        if refused {
            return port;
        }
    }
    panic!("every candidate is in use: {CLOSED_PORT_CANDIDATES:?}");
}

/// What the DNS server answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DnsAnswer {
    /// The name does not exist.
    NotFound,
    /// The name exists and has no address.
    NoData,
    /// One address.
    Address(Ipv4Addr),
}

/// A DNS server over TCP that answers every query the same way.
pub async fn dns_server(answer: DnsAnswer) -> SocketAddr {
    dns_server_that(move || answer).await
}

/// A DNS server over TCP that calls `answer` for every query and answers
/// with what it returns.
pub async fn dns_server_that(answer: impl Fn() -> DnsAnswer + Send + Sync + 'static) -> SocketAddr {
    let (listener, address) = listen().await;
    let answer = Arc::new(answer);
    accept_loop(listener, move |stream| serve_dns(stream, answer())).await;
    address
}

/// A DNS server over TCP that accepts connections and never answers.
pub async fn dns_server_that_stalls() -> SocketAddr {
    tcp_server_that_stalls().await
}

async fn serve_dns(mut stream: TcpStream, answer: DnsAnswer) {
    let mut length = [0u8; 2];
    if stream.read_exact(&mut length).await.is_err() {
        return;
    }
    let mut message = vec![0u8; u16::from_be_bytes(length).into()];
    if stream.read_exact(&mut message).await.is_err() {
        return;
    }
    let Ok(request) = Message::from_vec(&message) else {
        return;
    };
    let mut response = Message::response(request.metadata.id, OpCode::Query);
    response.metadata.response_code = match answer {
        DnsAnswer::NotFound => ResponseCode::NXDomain,
        _ => ResponseCode::NoError,
    };
    for query in &request.queries {
        if let DnsAnswer::Address(address) = answer {
            let record = Record::from_rdata(query.name().clone(), 0, RData::A(A(address)));
            response.add_answers(std::iter::once(record));
        }
    }
    let Ok(bytes) = response.to_vec() else { return };
    let _ = stream.write_all(&(bytes.len() as u16).to_be_bytes()).await;
    let _ = stream.write_all(&bytes).await;
}
