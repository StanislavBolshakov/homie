//! Stage 1: the hostname resolves, through the resolver the clients use, to
//! the expected address.
//!
//! One TCP query per check. The connection is not kept.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use hickory_net::proto::op::{DnsRequest, DnsRequestOptions, Message, Query, ResponseCode};
use hickory_net::proto::rr::{Name, RData, RecordType};
use hickory_net::runtime::{RuntimeProvider, Spawn, TokioRuntimeProvider};
use hickory_net::tcp::TcpClientStream;
use hickory_net::xfer::dns_multiplexer::DnsMultiplexer;
use hickory_net::xfer::{DnsExchange, DnsHandle, FirstAnswer};

use crate::model::Hostname;

/// Why the hostname did not resolve to the expected address.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DnsFailure {
    /// No address for the name: `NXDOMAIN`, or an empty answer.
    #[error("the hostname does not resolve")]
    NotFound,
    /// The name resolves, but not to the expected address.
    #[error("the hostname resolves to {resolved:?}, not to the expected address")]
    Mismatch {
        /// What the resolver answered.
        resolved: Vec<Ipv4Addr>,
    },
    /// The resolver did not answer, or not with a success.
    #[error("the resolver did not answer: {0}")]
    Unavailable(String),
}

/// Resolves `hostname` against `resolver` and checks every address against `expected`.
pub async fn resolve(
    resolver: SocketAddr,
    hostname: &Hostname,
    expected: Ipv4Addr,
    timeout: Duration,
) -> Result<(), DnsFailure> {
    let addresses = query_a(resolver, hostname, timeout).await?;
    if addresses.is_empty() {
        return Err(DnsFailure::NotFound);
    }
    if addresses.iter().any(|address| *address != expected) {
        return Err(DnsFailure::Mismatch {
            resolved: addresses,
        });
    }
    Ok(())
}

/// One query over a fresh connection. Connecting and asking together are
/// one bound.
async fn query_a(
    resolver: SocketAddr,
    hostname: &Hostname,
    timeout: Duration,
) -> Result<Vec<Ipv4Addr>, DnsFailure> {
    let name = Name::from_ascii(hostname.as_str())
        .map_err(|error| DnsFailure::Unavailable(error.to_string()))?;

    let mut message = Message::query();
    message.add_query(Query::query(name, RecordType::A));
    let request = DnsRequest::new(message, DnsRequestOptions::default());

    // The provider owns the background task of the exchange. It is dropped last.
    let provider = TokioRuntimeProvider::default();
    let (connection, sender) =
        TcpClientStream::<<TokioRuntimeProvider as RuntimeProvider>::Tcp>::new(
            resolver,
            None,
            Some(timeout),
            provider.clone(),
        );
    let asked = tokio::time::timeout(timeout, async {
        let stream = connection
            .await
            .map_err(|error| DnsFailure::Unavailable(error.to_string()))?;
        let multiplexer = DnsMultiplexer::new(stream, sender).with_timeout(timeout);
        let (exchange, background): (DnsExchange<TokioRuntimeProvider>, _) =
            DnsExchange::from_stream(multiplexer);
        provider.create_handle().spawn_bg(background);
        exchange
            .send(request)
            .first_answer()
            .await
            .map_err(|error| DnsFailure::Unavailable(error.to_string()))
    });
    let response = match asked.await {
        Err(_) => return Err(DnsFailure::Unavailable("timeout".to_owned())),
        Ok(Err(failure)) => return Err(failure),
        Ok(Ok(response)) => response,
    };
    match response.response_code {
        ResponseCode::NoError => {}
        ResponseCode::NXDomain => return Err(DnsFailure::NotFound),
        code => return Err(DnsFailure::Unavailable(code.to_string())),
    }
    Ok(response
        .answers
        .iter()
        .filter_map(|record| match &record.data {
            RData::A(address) => Some(address.0),
            _ => None,
        })
        .collect())
}
