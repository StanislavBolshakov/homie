//! The endpoints of the pod: `/livez`, `/readyz` and `/metrics`. Plain HTTP
//! on port 8080, served by `hyper`, with no Service of their own. `GET` and
//! `HEAD` alone are answered.
//!
//! `/readyz` says 200 once the Exposures were listed.

use std::convert::Infallible;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use bytes::Bytes;
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::http::header::ALLOW;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use metrics_exporter_prometheus::PrometheusHandle;
use tokio::net::{TcpListener, TcpStream};

/// The port of the endpoints, in the pod.
pub const PORT: u16 = 8080;

const TEXT: &str = "text/plain; charset=utf-8";

/// What `/readyz` says.
#[derive(Clone, Default)]
pub struct Ready(Arc<AtomicBool>);

impl Ready {
    /// The Exposures are listed.
    pub fn set(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Whether they are.
    pub fn is(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// One answer of the endpoints: the status, the type of the body, the body,
/// and the methods allowed when the request was not one of them.
pub fn answer(
    method: &Method,
    path: &str,
    ready: bool,
    metrics: &str,
) -> (StatusCode, &'static str, String, Option<&'static str>) {
    const PROMETHEUS: &str = "text/plain; version=0.0.4; charset=utf-8";
    if !matches!(*method, Method::GET | Method::HEAD) {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            TEXT,
            "GET and HEAD alone\n".to_owned(),
            Some("GET, HEAD"),
        );
    }
    match path {
        "/livez" => (StatusCode::OK, TEXT, "ok\n".to_owned(), None),
        "/readyz" if ready => (StatusCode::OK, TEXT, "ok\n".to_owned(), None),
        "/readyz" => (
            StatusCode::SERVICE_UNAVAILABLE,
            TEXT,
            "the Exposures are not listed yet\n".to_owned(),
            None,
        ),
        "/metrics" => (StatusCode::OK, PROMETHEUS, metrics.to_owned(), None),
        _ => (
            StatusCode::NOT_FOUND,
            TEXT,
            "not found: /livez, /readyz, /metrics\n".to_owned(),
            None,
        ),
    }
}

/// Serves the endpoints: one task per connection.
pub async fn serve(
    listener: TcpListener,
    ready: Ready,
    metrics: PrometheusHandle,
) -> std::io::Result<()> {
    crate::http::serve(listener, "endpoints", move |stream| {
        answer_on(stream, ready.clone(), metrics.clone())
    })
    .await
}

async fn answer_on(
    stream: TcpStream,
    ready: Ready,
    metrics: PrometheusHandle,
) -> hyper::Result<()> {
    crate::http::server(crate::http::HEADER_READ)
        .serve_connection(
            TokioIo::new(stream),
            service_fn(move |request: Request<Incoming>| {
                let (status, content_type, body, allow) = answer(
                    request.method(),
                    request.uri().path(),
                    ready.is(),
                    &metrics.render(),
                );
                let mut response = Response::builder()
                    .status(status)
                    .header("content-type", content_type);
                if let Some(allow) = allow {
                    response = response.header(ALLOW, allow);
                }
                async move {
                    Ok::<_, Infallible>(
                        response
                            .body(Full::new(Bytes::from(body)))
                            .expect("a response of a status and a text"),
                    )
                }
            }),
        )
        .await
}
