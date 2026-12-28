//! The shape of what the check sends, and the bound of every stage: the
//! servers here answer late, answer twice, or keep what the check asks.

mod common;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::fixture;
use common::{DnsAnswer, HOSTNAME, VIP, dns_server, response, server_config};
use hickory_net::proto::op::{Message, OpCode, ResponseCode};
use hickory_net::proto::rr::rdata::a::A;
use hickory_net::proto::rr::{Name, RData, Record, rdata::CNAME};
use homie::config::{ReadinessConfig, Schedule, Timeouts};
use homie::model::Hostname;
use homie::readiness::dns::DnsFailure;
use homie::readiness::http::HttpFailure;
use homie::readiness::tcp::TcpFailure;
use homie::readiness::{Failure, ProbeOutcome, Prober, Stage};
use homie::renderer::traefik;
use rustls::ServerConfig;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

fn hostname() -> Hostname {
    Hostname::parse(HOSTNAME).unwrap()
}

fn trusted() -> Vec<PathBuf> {
    vec![fixture().ca.clone()]
}

/// A configuration with a bound of two seconds on every stage.
fn config(resolver: SocketAddr, port: u16) -> ReadinessConfig {
    ReadinessConfig {
        resolver,
        port,
        ca_files: trusted(),
        insecure_tls: false,
        timeouts: Timeouts {
            dns: 2,
            tcp: 2,
            tls: 2,
            http: 2,
            endpoints: 5,
        },
        schedule: Schedule::default(),
    }
}

/// The failure of a report that is not ready.
fn failure(report: &homie::readiness::Report) -> Failure {
    report.result.clone().expect_err("the check must fail")
}

/// A DNS server over TCP that answers every query with `addresses` (`NXDOMAIN`
/// without one) and remembers the RD bit of every query it read.
async fn dns_server_custom(
    addresses: Vec<Ipv4Addr>,
    recursion: Arc<Mutex<Vec<bool>>>,
) -> SocketAddr {
    let listener = TcpListener::bind(SocketAddr::from((VIP, 0)))
        .await
        .expect("a port");
    let address = listener.local_addr().expect("the address");
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (addresses, recursion) = (addresses.clone(), Arc::clone(&recursion));
            tokio::spawn(serve_dns(stream, addresses, recursion));
        }
    });
    address
}

async fn serve_dns(
    mut stream: TcpStream,
    addresses: Vec<Ipv4Addr>,
    recursion: Arc<Mutex<Vec<bool>>>,
) {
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
    recursion
        .lock()
        .expect("the log of queries")
        .push(request.metadata.recursion_desired);
    let mut response = Message::response(request.metadata.id, OpCode::Query);
    response.metadata.response_code = if addresses.is_empty() {
        ResponseCode::NXDomain
    } else {
        ResponseCode::NoError
    };
    for name in request.queries.iter().map(|query| query.name().clone()) {
        for address in &addresses {
            response.add_answers(std::iter::once(Record::from_rdata(
                name.clone(),
                0,
                RData::A(A(*address)),
            )));
        }
    }
    let Ok(bytes) = response.to_vec() else { return };
    let _ = stream.write_all(&(bytes.len() as u16).to_be_bytes()).await;
    let _ = stream.write_all(&bytes).await;
}

/// A TLS server that answers `answer` and keeps the requests it read.
async fn tls_server_capturing(
    config: Arc<ServerConfig>,
    answer: Vec<u8>,
) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind(SocketAddr::from((VIP, 0)))
        .await
        .expect("a port");
    let address = listener.local_addr().expect("the address");
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&asked);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (config, answer, kept) = (Arc::clone(&config), answer.clone(), Arc::clone(&kept));
            tokio::spawn(async move {
                let Ok(mut tls) = TlsAcceptor::from(config).accept(stream).await else {
                    return;
                };
                let mut buffer = vec![0u8; 8192];
                let Ok(read) = tls.read(&mut buffer).await else {
                    return;
                };
                kept.lock()
                    .expect("the log of requests")
                    .push(String::from_utf8_lossy(&buffer[..read]).into_owned());
                let _ = tls.write_all(&answer).await;
                let _ = tls.shutdown().await;
            });
        }
    });
    (address, asked)
}

#[tokio::test]
async fn the_http_stage_ends_within_its_bound_when_the_answer_is_slow() {
    // Headers come late, the body never ends. The stage has one bound for the
    // request and its answer together, not one for each.
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let listener = TcpListener::bind(SocketAddr::from((VIP, 0)))
        .await
        .expect("a port");
    let address = listener.local_addr().expect("the address");
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("a client");
        let mut tls = TlsAcceptor::from(server_config(&fixture().cert))
            .accept(stream)
            .await
            .expect("a handshake");
        // Late headers: over half of the bound of the stage.
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let _ = tls
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nfive!")
            .await;
        std::future::pending::<()>().await;
    });
    let probe = Prober::new(&config(dns, address.port()), traefik::UNROUTED)
        .expect("the trust store loads");
    let start = Instant::now();
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(failure(&report), Failure::Http(HttpFailure::Timeout));
    assert!(
        start.elapsed() < Duration::from_millis(2500),
        "one bound for the stage: {:?}",
        start.elapsed()
    );
}

#[tokio::test]
async fn the_dns_stage_ends_within_its_bound_when_the_server_is_slow() {
    // The resolver accepts the connection late and never answers. Connecting
    // and asking together are one bound, not one for each.
    let listener = TcpListener::bind(SocketAddr::from((VIP, 0)))
        .await
        .expect("a port");
    let address = listener.local_addr().expect("the address");
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        // The connection is accepted and held, and no answer ever comes.
        let (held, _) = listener.accept().await.expect("a client");
        let _held = held;
        std::future::pending::<()>().await;
    });
    let mut setting = config(address, 443);
    setting.ca_files = Vec::new();
    setting.timeouts.dns = 2;
    let probe = Prober::new(&setting, traefik::UNROUTED).expect("the trust store loads");
    let start = Instant::now();
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(
        failure(&report),
        Failure::Dns(DnsFailure::Unavailable("timeout".to_owned()))
    );
    assert!(
        start.elapsed() < Duration::from_millis(2500),
        "one bound for the stage: {:?}",
        start.elapsed()
    );
}

#[tokio::test]
async fn the_query_asks_without_recursion() {
    // One query over TCP, without recursion: the check asks the zone data,
    // it does not chase a chain of names.
    let seen = Arc::new(Mutex::new(Vec::new()));
    let dns = dns_server_custom(vec![VIP], Arc::clone(&seen)).await;
    let port = common::closed_port().await;
    let mut setting = config(dns, port);
    setting.ca_files = Vec::new();
    let probe = Prober::new(&setting, traefik::UNROUTED).expect("the trust store loads");
    let report = probe.check(&hostname(), VIP).await;
    // The name resolved: the check went on to the closed port.
    assert_eq!(failure(&report), Failure::Tcp(TcpFailure::Refused));
    assert_eq!(*seen.lock().expect("the log of queries"), vec![false]);
}

/// A DNS server over TCP that answers every query with a CNAME to `target`
/// and the `addresses` of the target, the way a resolver answers a chain it
/// holds.
async fn dns_server_cname(target: &'static str, addresses: Vec<Ipv4Addr>) -> SocketAddr {
    let listener = TcpListener::bind(SocketAddr::from((VIP, 0)))
        .await
        .expect("a port");
    let address = listener.local_addr().expect("the address");
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let addresses = addresses.clone();
            tokio::spawn(serve_dns_cname(stream, target, addresses));
        }
    });
    address
}

async fn serve_dns_cname(mut stream: TcpStream, target: &'static str, addresses: Vec<Ipv4Addr>) {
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
    let Ok(target) = Name::from_ascii(target) else {
        return;
    };
    let mut response = Message::response(request.metadata.id, OpCode::Query);
    response.metadata.response_code = ResponseCode::NoError;
    for query in &request.queries {
        let asked = query.name().clone();
        response.add_answers(std::iter::once(Record::from_rdata(
            asked,
            300,
            RData::CNAME(CNAME(target.clone())),
        )));
        for address in &addresses {
            response.add_answers(std::iter::once(Record::from_rdata(
                target.clone(),
                300,
                RData::A(A(*address)),
            )));
        }
    }
    let Ok(bytes) = response.to_vec() else { return };
    let _ = stream.write_all(&(bytes.len() as u16).to_be_bytes()).await;
    let _ = stream.write_all(&bytes).await;
}

#[tokio::test]
async fn the_addresses_behind_a_cname_are_read() {
    // The resolver answers the chain itself: the CNAME of the answer is
    // skipped, and the addresses of its target are the ones compared against
    // the expected one.
    let dns = dns_server_cname("alias.example.com", vec![VIP]).await;
    let mut setting = config(dns, common::closed_port().await);
    setting.ca_files = Vec::new();
    let probe = Prober::new(&setting, traefik::UNROUTED).expect("the trust store loads");
    let report = probe.check(&hostname(), VIP).await;
    // The name resolved: the check went on to the closed port.
    assert_eq!(failure(&report), Failure::Tcp(TcpFailure::Refused));
}

#[tokio::test]
async fn a_second_record_that_points_elsewhere_is_a_mismatch() {
    // A record that points away from the VIP is a DNS problem, reported as
    // one, even next to the expected one.
    let elsewhere = Ipv4Addr::new(127, 0, 0, 2);
    let dns = dns_server_custom(vec![VIP, elsewhere], Arc::new(Mutex::new(Vec::new()))).await;
    let mut setting = config(dns, 443);
    setting.ca_files = Vec::new();
    let probe = Prober::new(&setting, traefik::UNROUTED).expect("the trust store loads");
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(
        failure(&report),
        Failure::Dns(DnsFailure::Mismatch {
            resolved: vec![VIP, elsewhere]
        })
    );
    // Both records the expected one: the check goes on.
    let dns = dns_server_custom(vec![VIP, VIP], Arc::new(Mutex::new(Vec::new()))).await;
    let probe = Prober::new(&config(dns, common::closed_port().await), traefik::UNROUTED)
        .expect("the trust store loads");
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(failure(&report), Failure::Tcp(TcpFailure::Refused));
}

#[tokio::test]
async fn an_answer_without_a_length_is_read_to_the_end_of_the_connection() {
    // HTTP/1.0: no `Content-Length`, the close of the connection ends the
    // body. The answer still proves a route.
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let (port, _) = tls_server_capturing(
        server_config(&fixture().cert),
        b"HTTP/1.0 200 OK\r\n\r\na login page".to_vec(),
    )
    .await;
    let probe =
        Prober::new(&config(dns, port.port()), traefik::UNROUTED).expect("the trust store loads");
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(report.result, Ok(ProbeOutcome::Served { status: 200 }));
}

#[tokio::test]
async fn a_check_that_ran_out_of_http_time_closes_its_connection() {
    // The stage asks `Connection: close`, so its connection is not reusable:
    // when the stage gives up at its bound, the connection ends and the
    // socket goes with it, without a wait for the entry point to time out.
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let listener = TcpListener::bind(SocketAddr::from((VIP, 0)))
        .await
        .expect("a port");
    let address = listener.local_addr().expect("the address");
    let closed = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&closed);
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("a client");
        let mut tls = TlsAcceptor::from(server_config(&fixture().cert))
            .accept(stream)
            .await
            .expect("a handshake");
        let mut buffer = vec![0u8; 8192];
        let _ = tls.read(&mut buffer).await;
        // The request came, and no answer ever goes out. The check gives
        // up; when its socket is closed, this read says so.
        loop {
            match tls.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
        seen.store(true, Ordering::Release);
        std::future::pending::<()>().await;
    });
    let mut setting = config(dns, address.port());
    setting.timeouts.http = 1;
    let probe = Prober::new(&setting, traefik::UNROUTED).expect("the trust store loads");
    let start = Instant::now();
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(failure(&report), Failure::Http(HttpFailure::Timeout));
    // The stage gives up at its own bound, the one second of
    // `readiness.timeouts.http`, not at the bound of another stage.
    assert!(
        start.elapsed() < Duration::from_millis(1500),
        "the bound of the http stage: {:?}",
        start.elapsed()
    );
    let given_up = Instant::now();
    while !closed.load(Ordering::Acquire) {
        assert!(
            given_up.elapsed() < Duration::from_secs(3),
            "the socket of the stalled check was left open"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn an_answer_that_starts_with_a_continue_is_not_the_answer() {
    // `HTTP/1.1 100 Continue` is interim: the stage waits for the real
    // answer, and that one decides.
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let mut answer = b"HTTP/1.1 100 Continue\r\n\r\n".to_vec();
    answer.extend(response("200 OK", &[], "ok"));
    let (port, _) = tls_server_capturing(server_config(&fixture().cert), answer).await;
    let probe =
        Prober::new(&config(dns, port.port()), traefik::UNROUTED).expect("the trust store loads");
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(report.result, Ok(ProbeOutcome::Served { status: 200 }));
}

#[tokio::test]
async fn a_chunked_answer_is_read_as_one() {
    // `Transfer-Encoding: chunked` is an answer like any other: the chunks
    // are decoded, and what they carried is the body.
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let (port, _) = tls_server_capturing(
        server_config(&fixture().cert),
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nhi\r\n0\r\n\r\n".to_vec(),
    )
    .await;
    let probe =
        Prober::new(&config(dns, port.port()), traefik::UNROUTED).expect("the trust store loads");
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(report.result, Ok(ProbeOutcome::Served { status: 200 }));
}

#[tokio::test]
async fn an_answer_without_a_reason_phrase_is_an_answer() {
    // The reason phrase of the status line may be empty: `HTTP/1.1 200`
    // alone says the same as `HTTP/1.1 200 OK`.
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let (port, _) = tls_server_capturing(
        server_config(&fixture().cert),
        b"HTTP/1.1 200\r\nContent-Length: 2\r\n\r\nok".to_vec(),
    )
    .await;
    let probe =
        Prober::new(&config(dns, port.port()), traefik::UNROUTED).expect("the trust store loads");
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(report.result, Ok(ProbeOutcome::Served { status: 200 }));
}

#[tokio::test]
async fn an_answer_with_a_header_block_beyond_the_reader_is_bounded() {
    // A header block of tens of kilobytes is not an answer the check reads
    // as one: it ends at once, with a failure, and does not hang.
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let mut answer = b"HTTP/1.1 200 OK\r\n".to_vec();
    for index in 0..400 {
        answer.extend_from_slice(
            format!("X-Filler-{index}: 0123456789012345678901234567890123456789\r\n").as_bytes(),
        );
    }
    answer.extend_from_slice(b"\r\na route answered");
    let (port, _) = tls_server_capturing(server_config(&fixture().cert), answer).await;
    let probe =
        Prober::new(&config(dns, port.port()), traefik::UNROUTED).expect("the trust store loads");
    let start = Instant::now();
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(failure(&report).stage(), Stage::Http);
    assert_eq!(failure(&report).reason(), "HttpFailed");
    assert!(
        start.elapsed() < Duration::from_millis(2500),
        "bounded: {:?}",
        start.elapsed()
    );
}

#[tokio::test]
async fn the_request_asks_for_the_hostname_not_for_the_port() {
    // Stage 4 asks for the hostname in Host, on the port of the entry
    // points: 443 or another one.
    let dns = dns_server(DnsAnswer::Address(VIP)).await;
    let (port, asked) = tls_server_capturing(
        server_config(&fixture().cert),
        response("200 OK", &[], "ok"),
    )
    .await;
    let probe =
        Prober::new(&config(dns, port.port()), traefik::UNROUTED).expect("the trust store loads");
    let report = probe.check(&hostname(), VIP).await;
    assert_eq!(report.result, Ok(ProbeOutcome::Served { status: 200 }));
    let requests = asked.lock().expect("the log of requests").join("\n");
    // One request, for the root, in HTTP/1.1.
    assert!(requests.starts_with("GET / HTTP/1.1\r\n"), "{requests:?}");
    // The name of the header as HTTP/1 writes it: the value is the hostname.
    assert!(
        requests.contains("host: git.example.com\r\n"),
        "{requests:?}"
    );
    assert!(
        !requests.contains(&format!("git.example.com:{}", port.port())),
        "{requests:?}"
    );
}
