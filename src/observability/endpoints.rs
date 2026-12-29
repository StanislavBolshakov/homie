//! The endpoints of the pod: `/livez`, `/readyz` and `/metrics`. Plain HTTP
//! on port 8080, served by `hyper`, with no Service of their own.
//!
//! `/readyz` says 200 once the Exposures were listed.

use std::convert::Infallible;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use metrics_exporter_prometheus::PrometheusHandle;
use tokio::net::{TcpListener, TcpStream};

/// The port of the endpoints, in the pod.
pub const PORT: u16 = 8080;

/// How long the endpoints wait before they accept again once the listener
/// failed: the error may stay, a lack of descriptors for one, and the loop
/// would spin on it.
const AFTER_FAILURE: Duration = Duration::from_secs(1);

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

/// One answer of the endpoints: the status, the type of the body, the body.
pub fn answer(path: &str, ready: bool, metrics: &str) -> (StatusCode, &'static str, String) {
    const TEXT: &str = "text/plain; charset=utf-8";
    const PROMETHEUS: &str = "text/plain; version=0.0.4; charset=utf-8";
    match path {
        "/livez" => (StatusCode::OK, TEXT, "ok\n".to_owned()),
        "/readyz" if ready => (StatusCode::OK, TEXT, "ok\n".to_owned()),
        "/readyz" => (
            StatusCode::SERVICE_UNAVAILABLE,
            TEXT,
            "the Exposures are not listed yet\n".to_owned(),
        ),
        "/metrics" => (StatusCode::OK, PROMETHEUS, metrics.to_owned()),
        _ => (
            StatusCode::NOT_FOUND,
            TEXT,
            "not found: /livez, /readyz, /metrics\n".to_owned(),
        ),
    }
}

/// Serves the endpoints: one task per connection.
pub async fn serve(
    listener: TcpListener,
    ready: Ready,
    metrics: PrometheusHandle,
) -> std::io::Result<()> {
    loop {
        let (stream, _) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                tracing::warn!(%error, "a connection to the endpoints was not accepted");
                tokio::time::sleep(AFTER_FAILURE).await;
                continue;
            }
        };
        let (ready, metrics) = (ready.clone(), metrics.clone());
        tokio::spawn(async move {
            if let Err(error) = answer_on(stream, ready, metrics).await {
                tracing::debug!(%error, "a connection to the endpoints ended early");
            }
        });
    }
}

async fn answer_on(
    stream: TcpStream,
    ready: Ready,
    metrics: PrometheusHandle,
) -> hyper::Result<()> {
    http1::Builder::new()
        .keep_alive(true)
        .serve_connection(
            TokioIo::new(stream),
            service_fn(move |request: Request<Incoming>| {
                let (status, content_type, body) =
                    answer(request.uri().path(), ready.is(), &metrics.render());
                async move {
                    Ok::<_, Infallible>(
                        Response::builder()
                            .status(status)
                            .header("content-type", content_type)
                            .body(Full::new(Bytes::from(body)))
                            .expect("a response of a status and a text"),
                    )
                }
            }),
        )
        .await
}
