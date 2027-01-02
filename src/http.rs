//! A listener of HTTP/1.1 connections: one task per connection, so that a
//! client which connects and says nothing holds its own task and nothing
//! else, and for no longer than the time to read a request: past it, the
//! connection is closed. After a failed accept the loop waits a second
//! before the next one: the error may stay, a lack of descriptors for one,
//! and the loop would spin on it.

use std::future::Future;
use std::time::Duration;

use hyper::server::conn::http1;
use hyper_util::rt::TokioTimer;
use tokio::net::{TcpListener, TcpStream};

/// How long to wait before the next accept once one failed.
const AFTER_FAILURE: Duration = Duration::from_secs(1);

/// How long a connection has to bring the headers of a request, each
/// request of it.
pub const HEADER_READ: Duration = Duration::from_secs(30);

/// A server of HTTP/1.1 connections: kept alive, and closed when the headers
/// of a request do not come whole within `read`.
pub fn server(read: Duration) -> http1::Builder {
    let mut server = http1::Builder::new();
    server
        .keep_alive(true)
        .timer(TokioTimer::new())
        .header_read_timeout(read);
    server
}

/// Accepts for as long as the runtime lives, and answers every connection
/// with what `on_connection` makes of its stream. `who` names the listener
/// in the log.
pub async fn serve<F, Fut>(
    listener: TcpListener,
    who: &'static str,
    on_connection: F,
) -> std::io::Result<()>
where
    F: Fn(TcpStream) -> Fut + Clone + Send + 'static,
    Fut: Future<Output = hyper::Result<()>> + Send + 'static,
{
    loop {
        let (stream, _) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                tracing::warn!(%error, "a connection to the {who} was not accepted");
                tokio::time::sleep(AFTER_FAILURE).await;
                continue;
            }
        };
        let on_connection = on_connection.clone();
        tokio::spawn(async move {
            if let Err(error) = on_connection(stream).await {
                tracing::debug!(%error, "a connection to the {who} ended early");
            }
        });
    }
}
