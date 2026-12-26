//! Stage 2: the entry point accepts a TCP connection.

use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use tokio::net::TcpStream;

/// Why no connection was made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TcpFailure {
    /// The port is closed: nothing listens there.
    #[error("connection refused")]
    Refused,
    /// Nothing answered in time.
    #[error("no connection within the timeout")]
    Timeout,
    /// The operating system refused for another reason.
    #[error("{0}")]
    Other(String),
}

/// Connects to `address` on `port`. The connection itself is bounded.
pub async fn connect(
    address: Ipv4Addr,
    port: u16,
    timeout: Duration,
) -> Result<TcpStream, TcpFailure> {
    match tokio::time::timeout(timeout, TcpStream::connect((IpAddr::V4(address), port))).await {
        Err(_) => Err(TcpFailure::Timeout),
        Ok(Err(error)) => Err(match error.kind() {
            io::ErrorKind::ConnectionRefused => TcpFailure::Refused,
            io::ErrorKind::TimedOut => TcpFailure::Timeout,
            _ => TcpFailure::Other(error.to_string()),
        }),
        Ok(Ok(stream)) => Ok(stream),
    }
}
