//! Stage 4: something answers over HTTP.
//!
//! One `GET /` with the hostname in the `Host` header, over the TLS stream of
//! stage 3. The body is read up to a small bound: it takes a few bytes to
//! recognise the answer of the ingress when it has no route, and nothing
//! else is done with it.

use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::body::Incoming;
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};

use crate::model::Hostname;

/// The most that is read of an answer.
pub const MAX_BODY_BYTES: usize = 4096;

/// Who asks.
pub const USER_AGENT: &str = "homie-readiness";

/// What answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// The status code.
    pub status: u16,
    /// The beginning of the body, at most [`MAX_BODY_BYTES`].
    pub body: Vec<u8>,
}

/// Why nothing answered, or why the answer could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HttpFailure {
    /// No answer in time.
    #[error("no answer within the timeout")]
    Timeout,
    /// The answer is not HTTP, or the connection broke.
    #[error("the answer could not be read: {0}")]
    Protocol(String),
}

/// Sends `GET /` for `hostname` over `io` and reads the answer. One bound for
/// the whole stage: the request, the answer and its body together.
pub async fn get_root<IO>(
    io: IO,
    hostname: &Hostname,
    timeout: Duration,
) -> Result<Response, HttpFailure>
where
    IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let asked = tokio::time::timeout(timeout, async {
        let (mut sender, connection) = http1::handshake::<_, Full<Bytes>>(TokioIo::new(io))
            .await
            .map_err(|error| HttpFailure::Protocol(error.to_string()))?;
        tokio::spawn(async move {
            let _ = connection.await;
        });

        let request = Request::builder()
            .uri("/")
            .header(hyper::header::HOST, hostname.as_str())
            .header(hyper::header::USER_AGENT, USER_AGENT)
            .header(hyper::header::CONNECTION, "close")
            .body(Full::<Bytes>::new(Bytes::new()))
            .map_err(|error| HttpFailure::Protocol(error.to_string()))?;

        let response = sender
            .send_request(request)
            .await
            .map_err(|error| HttpFailure::Protocol(error.to_string()))?;
        let status = response.status().as_u16();
        let mut body = response.into_body();
        let body = read_bounded(&mut body).await?;
        Ok(Response { status, body })
    });
    match asked.await {
        // The bound is the stage's, not a step's: `Err(_)` is its timeout.
        Err(_) => Err(HttpFailure::Timeout),
        Ok(Err(error)) => Err(error),
        Ok(Ok(response)) => Ok(response),
    }
}

/// Reads the body up to [`MAX_BODY_BYTES`]. A longer body is cut, not drained:
/// the connection is not reused.
async fn read_bounded(body: &mut Incoming) -> Result<Vec<u8>, HttpFailure> {
    let mut collected = Vec::new();
    while collected.len() < MAX_BODY_BYTES {
        let Some(frame) = body.frame().await else {
            break;
        };
        let frame = frame.map_err(|error| HttpFailure::Protocol(error.to_string()))?;
        let Ok(data) = frame.into_data() else {
            continue;
        };
        let take = data.len().min(MAX_BODY_BYTES - collected.len());
        collected.extend_from_slice(&data[..take]);
    }
    Ok(collected)
}
